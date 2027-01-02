use std::collections::{HashMap, HashSet};

use replay_control_core_server::favorites::list_favorite_names;
use replay_control_core_server::storage::StorageLocation;

use super::LibraryService;

/// Per-system set of favorited filenames, kept warm until invalidated
/// (explicitly by mutation server_fns, or by the inotify watcher on
/// `_favorites/` changes).
///
/// Populated from marker filenames alone. The first page after startup waits
/// for this, and community packs ship thousands of markers, so opening each one
/// would stall it for minutes on NFS.
pub(in crate::api) struct FavoritesCache {
    pub(in crate::api) data: HashMap<String, HashSet<String>>,
}

impl FavoritesCache {
    pub(in crate::api) async fn load(storage: &StorageLocation) -> Self {
        let names = list_favorite_names(storage).await.unwrap_or_default();
        let mut data: HashMap<String, HashSet<String>> = HashMap::new();
        for name in names {
            data.entry(name.system)
                .or_default()
                .insert(name.rom_filename);
        }
        Self { data }
    }
}

impl LibraryService {
    /// Ensure the favorites cache is populated and apply `f` to its data.
    ///
    /// Single-flight on miss: only the first concurrent caller walks the
    /// favorites directory; the rest wait on the write lock and read the
    /// freshly-populated cache.
    async fn with_favorites<R>(
        &self,
        storage: &StorageLocation,
        f: impl Fn(&HashMap<String, HashSet<String>>) -> R,
    ) -> R {
        if let Some(ref cache) = *self.favorites.read().await {
            return f(&cache.data);
        }

        let mut guard = self.favorites.write().await;
        if let Some(ref cache) = *guard {
            return f(&cache.data);
        }

        let new_cache = FavoritesCache::load(storage).await;
        let result = f(&new_cache.data);
        *guard = Some(new_cache);
        result
    }

    /// Get the set of favorited filenames for a system.
    /// Uses a cached favorites list to avoid per-request filesystem reads.
    pub async fn get_favorites_set(
        &self,
        storage: &StorageLocation,
        system: &str,
    ) -> HashSet<String> {
        self.with_favorites(storage, |data| {
            data.get(system).cloned().unwrap_or_default()
        })
        .await
    }

    /// Return which of the given `(system, filename)` entries are favorited,
    /// testing membership against the cached favorites under a single read lock.
    /// Avoids cloning a whole per-system `HashSet` per request (the list/search
    /// enrichment path only needs membership, not the set itself).
    pub async fn favorited_entries(
        &self,
        storage: &StorageLocation,
        entries: &[(String, String)],
    ) -> HashSet<(String, String)> {
        self.with_favorites(storage, |data| {
            entries
                .iter()
                .filter(|(system, filename)| {
                    data.get(system).is_some_and(|set| set.contains(filename))
                })
                .cloned()
                .collect()
        })
        .await
    }

    /// Get the most-favorited system and its favorited filenames.
    /// Uses the cached favorites — no filesystem access on cache hit.
    pub async fn get_top_favorited_system(
        &self,
        storage: &StorageLocation,
    ) -> Option<(String, Vec<String>)> {
        self.with_favorites(storage, Self::top_system_from_data)
            .await
    }

    fn top_system_from_data(
        data: &HashMap<String, HashSet<String>>,
    ) -> Option<(String, Vec<String>)> {
        data.iter()
            .max_by_key(|(_, files)| files.len())
            .map(|(system, files)| (system.clone(), files.iter().cloned().collect()))
    }

    /// Get all systems that have favorites, with their filenames.
    /// Used by recommendations to rotate across favorited systems.
    pub async fn get_all_favorited_systems(
        &self,
        storage: &StorageLocation,
    ) -> Option<HashMap<String, Vec<String>>> {
        self.with_favorites(storage, |data| {
            let result: HashMap<String, Vec<String>> = data
                .iter()
                .filter(|(_, files)| !files.is_empty())
                .map(|(system, files)| (system.clone(), files.iter().cloned().collect()))
                .collect();
            if result.is_empty() {
                None
            } else {
                Some(result)
            }
        })
        .await
    }

    /// Get the total count of favorited games (all systems).
    /// Uses the cached favorites to avoid filesystem traversal.
    pub async fn get_favorites_count(&self, storage: &StorageLocation) -> usize {
        self.with_favorites(storage, |data| data.values().map(|s| s.len()).sum())
            .await
    }
}

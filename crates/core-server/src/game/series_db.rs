use crate::catalog_pool::with_catalog;

pub(crate) const SERIES_COL_NAMES: &[&str] = &[
    "system",
    "platform_inferred",
    "game_id",
    "game_title",
    "aliases",
    "series_id",
    "series_name",
    "series_order",
    "follows_id",
    "follows",
    "followed_by_id",
    "followed_by",
];

/// Get all unique series names.
pub async fn all_series_names() -> Vec<String> {
    with_catalog(|conn| {
        let mut stmt = conn.prepare_cached(
            "SELECT DISTINCT series_name FROM series_entry \
                 WHERE series_name != '' ORDER BY series_name",
        )?;
        let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
        rows.collect::<rusqlite::Result<Vec<_>>>()
    })
    .await
    .unwrap_or_default()
}

/// Total number of entries in the series database.
pub async fn entry_count() -> usize {
    with_catalog(|conn| {
        conn.query_row("SELECT COUNT(*) FROM series_entry", [], |row| {
            row.get::<_, i64>(0)
        })
    })
    .await
    .unwrap_or(0) as usize
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog_pool::{init_test_catalog, using_stub_data};

    use replay_control_core::title_utils::normalize_for_wikidata;

    async fn system_series_entries(system: &'static str) -> Vec<(String, String, Option<i32>)> {
        with_catalog(move |conn| {
            let mut stmt = conn.prepare(
                "SELECT game_title, series_name, series_order FROM series_entry WHERE system = ?1",
            )?;
            stmt.query_map([system], |row| {
                Ok((
                    normalize_for_wikidata(row.get_ref(0)?.as_str()?),
                    row.get(1)?,
                    row.get(2)?,
                ))
            })?
            .collect()
        })
        .await
        .unwrap()
    }

    async fn lookup_series(
        system: &'static str,
        title: &str,
    ) -> Vec<(String, String, Option<i32>)> {
        system_series_entries(system)
            .await
            .into_iter()
            .filter(|row| row.0 == title)
            .collect()
    }

    #[tokio::test]
    async fn series_db_not_empty() {
        init_test_catalog().await;
        assert!(
            entry_count().await > 0,
            "Series DB should have entries (check data/wikidata/series.json)"
        );
    }

    #[tokio::test]
    async fn series_db_has_known_series() {
        init_test_catalog().await;
        let names = all_series_names().await;
        let expected = ["Mega Man", "Streets of Rage", "Sonic the Hedgehog"];
        for name in &expected {
            assert!(
                names.iter().any(|n| n == name),
                "Series DB should contain '{name}'"
            );
        }
    }

    #[tokio::test]
    async fn lookup_streets_of_rage() {
        init_test_catalog().await;
        let entries = lookup_series("sega_smd", "streets of rage 2").await;
        assert!(
            !entries.is_empty(),
            "Should find Streets of Rage 2 on sega_smd"
        );
        let entry = &entries[0];
        assert_eq!(entry.1, "Streets of Rage");
        assert_eq!(entry.2, Some(2));
    }

    #[tokio::test]
    async fn system_entries_nes() {
        init_test_catalog().await;
        let entries = system_series_entries("nintendo_nes").await;
        let min_expected = if using_stub_data() { 2 } else { 50 };
        assert!(
            entries.len() > min_expected,
            "NES should have {}+ series entries, got {}",
            min_expected,
            entries.len()
        );
    }

    #[tokio::test]
    async fn normalized_title_matching() {
        init_test_catalog().await;
        let entries = lookup_series("nintendo_nes", "mega man 2").await;
        assert!(
            !entries.is_empty(),
            "Should find Mega Man 2 by normalized title"
        );
    }

    #[tokio::test]
    async fn system_entries_arcade_fbneo() {
        init_test_catalog().await;
        let entries = system_series_entries("arcade_fbneo").await;
        let min_expected = if using_stub_data() { 1 } else { 400 };
        assert!(
            entries.len() > min_expected,
            "arcade_fbneo should have {}+ series entries, got {}",
            min_expected,
            entries.len()
        );
    }

    #[tokio::test]
    async fn donpachi_entries_exist() {
        init_test_catalog().await;
        let entries = lookup_series("arcade_fbneo", "donpachi").await;
        assert!(!entries.is_empty(), "Should find DonPachi on arcade_fbneo");
        assert_eq!(entries[0].1, "DonPachi");
    }
}

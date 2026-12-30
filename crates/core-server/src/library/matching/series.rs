//! Resolve game identity once during enrichment. Only the catalog index is shared.
use std::collections::{HashMap, HashSet};
use std::path::Path;

use replay_control_core::error::{Error, Result};
use replay_control_core::systems::{arcade_source_priority, is_arcade_system};
use replay_control_core::title_utils::{
    base_title, normalize_for_wikidata as normalize, roman_to_arabic_suffix,
};
use rusqlite::{Connection, types::Type};
use tokio::sync::OnceCell;

use crate::catalog_pool::{series_schema_outdated, with_catalog};
use crate::library_db::{GameEntry, SeriesInsert};

#[derive(Clone, Copy, PartialEq)]
enum MatchKind {
    Direct,
    Edition,
    Franchise,
}

#[derive(Default)]
struct Index {
    games: Vec<Game>,
    canonical: HashMap<String, Vec<usize>>,
    aliases: HashMap<String, Vec<usize>>,
    shared: HashMap<String, usize>,
    arcade: HashMap<String, HashMap<String, usize>>,
}

#[derive(Default)]
struct Game {
    id: String,
    name: String,
    systems: Vec<String>,
    memberships: Vec<Membership>,
    previous: Link,
    next: Link,
}

struct Membership {
    id: String,
    name: String,
    order: Option<i32>,
}

#[derive(Default)]
struct Link {
    id: String,
    title: String,
}

impl Link {
    fn resolve(&self, titles: &HashMap<&str, &str>) -> Option<String> {
        if let Some(title) = titles.get(self.id.as_str()) {
            return Some((*title).to_owned());
        }
        (!self.title.is_empty() && self.title != self.id).then(|| self.title.clone())
    }
}

fn alternative_conjunction(title: &str) -> Option<String> {
    if title.contains(" & ") {
        Some(title.replace(" & ", " and "))
    } else if title.contains(" and ") {
        Some(title.replace(" and ", " & "))
    } else {
        None
    }
}

fn shares_word(a: &str, b: &str) -> bool {
    a.split_whitespace().any(|word| {
        !matches!(
            word,
            "the"
                | "a"
                | "and"
                | "of"
                | "in"
                | "super"
                | "edition"
                | "version"
                | "world"
                | "championship"
                | "ultimate"
        ) && !word.chars().all(|ch| ch.is_ascii_digit())
            && b.split_whitespace().any(|other| other == word)
    })
}

fn numbered(title: &str) -> bool {
    title.ends_with(|ch: char| ch.is_ascii_digit()) || roman_to_arabic_suffix(title).is_some()
}

fn edition_title(title: &str) -> Option<&str> {
    for suffix in [
        " black label",
        " tamashii",
        " tamashii edition",
        " special edition",
        " limited edition",
        " anniversary edition",
        " collector's edition",
    ] {
        if let Some(stem) = title.strip_suffix(suffix) {
            return Some(stem);
        }
    }
    let (stem, version) = title.rsplit_once(' ')?;
    if version
        .split('.')
        .all(|v| !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit()))
    {
        return stem
            .strip_suffix(" ver")
            .or_else(|| stem.strip_suffix(" ver."))
            .or_else(|| stem.strip_suffix(" version"));
    }
    None
}

impl Index {
    fn load(conn: &Connection) -> rusqlite::Result<Self> {
        let mut index = Self::default();
        let mut ids = HashMap::new();
        let mut stmt = conn.prepare(
            "SELECT game_id, game_title, system, series_id, series_name, series_order,
              follows_id, follows, followed_by_id, followed_by, aliases, platform_inferred
              FROM series_entry WHERE series_id<>'' ORDER BY game_id,series_id,system",
        )?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            let id: String = row.get(0)?;
            let key = if let Some(&key) = ids.get(&id) {
                key
            } else {
                let key = index.games.len();
                ids.insert(id.clone(), key);
                let title = row.get_ref(1)?.as_str()?;
                let name = normalize(title);
                index.canonical.entry(name.clone()).or_default().push(key);
                let mut aliases: Vec<String> = serde_json::from_str(&row.get::<_, String>(10)?)
                    .map_err(|e| {
                        rusqlite::Error::FromSqlConversionFailure(10, Type::Text, Box::new(e))
                    })?;
                let spellings = aliases
                    .iter()
                    .map(String::as_str)
                    .chain([title])
                    .filter_map(|t| alternative_conjunction(&t.to_ascii_lowercase()))
                    .collect::<Vec<_>>();
                aliases.extend(spellings);
                let predecessor = row.get_ref(7)?.as_str()?;
                // Regional titles can number a sequel whose official alias shares the
                // predecessor's full name and the same subtitle as the catalog title.
                if let Some((_, subtitle)) = title.split_once(": ")
                    && !predecessor.is_empty()
                    && predecessor != title
                    && aliases
                        .iter()
                        .any(|alias| alias.split_once(": ") == Some((predecessor, subtitle)))
                    && !numbered(&normalize(predecessor))
                {
                    let numbered_name = format!("{} ii", normalize(predecessor));
                    index.aliases.entry(numbered_name).or_default().push(key);
                }
                for alias in aliases {
                    let alt = normalize(&alias);
                    let subtitle = title
                        .split_once(": ")
                        .is_some_and(|(_, t)| normalize(t) == alt);
                    if alt != name && !subtitle && shares_word(&alt, &name) {
                        let candidates = index.aliases.entry(alt).or_default();
                        if candidates.last() != Some(&key) {
                            candidates.push(key);
                        }
                    }
                }
                index.games.push(Game {
                    id,
                    name,
                    previous: Link {
                        id: row.get(6)?,
                        title: row.get(7)?,
                    },
                    next: Link {
                        id: row.get(8)?,
                        title: row.get(9)?,
                    },
                    ..Game::default()
                });
                key
            };
            let game = &mut index.games[key];
            let system: String = row.get(2)?;
            if !row.get::<_, bool>(11)? && !game.systems.contains(&system) {
                game.systems.push(system);
            }
            let series: String = row.get(3)?;
            if !game.memberships.iter().any(|m| m.id == series) {
                game.memberships.push(Membership {
                    id: series,
                    name: row.get(4)?,
                    order: row.get(5)?,
                });
            }
        }
        // An alias of the original must not swallow a numbered sequel (Gunbird 2).
        // Regional renumbering, such as Final Fantasy II / IV, remains valid.
        for (name, ids) in &mut index.aliases {
            if index.canonical.contains_key(name) && numbered(name) {
                ids.retain(|&key| numbered(&index.games[key].name));
            }
        }
        // Homonyms can agree on a franchise without identifying the installment.
        for (name, ids) in &index.canonical {
            if ids.len() < 2 {
                continue;
            }
            let memberships: Vec<_> = index.games[ids[0]]
                .memberships
                .iter()
                .filter(|m| {
                    ids.iter().all(|&i| {
                        index.games[i]
                            .memberships
                            .iter()
                            .any(|other| other.id == m.id)
                    })
                })
                .map(|m| Membership {
                    id: m.id.clone(),
                    name: m.name.clone(),
                    order: None,
                })
                .collect();
            if !memberships.is_empty() {
                index.shared.insert(name.clone(), index.games.len());
                index.games.push(Game {
                    memberships,
                    ..Game::default()
                });
            }
        }
        index.load_arcade(conn)?;
        Ok(index)
    }

    // Only propagate a clone's identity to its parent when the family agrees.
    fn load_arcade(&mut self, conn: &Connection) -> rusqlite::Result<()> {
        let mut stmt=conn.prepare("SELECT child.source, child.parent, child.display_name, parent.display_name,child.rom_name
            FROM arcade_game child JOIN arcade_game parent ON parent.source=child.source AND parent.rom_name=child.parent
            WHERE child.parent<>'' AND child.is_bios=0 AND parent.is_bios=0")?;
        let mut rows = stmt.query([])?;
        let mut families = HashMap::new();
        while let Some(row) = rows.next()? {
            let name = normalize(&base_title(row.get_ref(2)?.as_str()?));
            let source = row.get::<_, String>(0)?;
            let short = row.get::<_, String>(1)?;
            let parent = normalize(&base_title(row.get_ref(3)?.as_str()?));
            let group = families
                .entry((source, short))
                .or_insert_with(|| (HashSet::new(), Vec::new(), parent));
            // A parent's specific title outweighs a generic prefix shared by its clones.
            if let Some(ids) = self.canonical.get(&name) {
                for &key in ids {
                    if self.games[key].systems.iter().any(|s| is_arcade_system(s))
                        && shares_word(&name, &group.2)
                    {
                        group.0.insert(key);
                    }
                }
            }
            group.1.push(row.get::<_, String>(4)?);
        }
        for ((source, parent), (keys, children, name)) in families {
            let mut keys = keys.into_iter();
            let Some(key) = keys.next() else { continue };
            if keys.next().is_some() {
                continue;
            }
            if self
                .canonical
                .get(&name)
                .is_some_and(|ids| !ids.contains(&key))
            {
                continue;
            }
            let mapping = self.arcade.entry(source).or_default();
            mapping.insert(parent, key);
            mapping.extend(children.into_iter().map(|child| (child, key)));
        }
        Ok(())
    }

    fn identify(&self, system: &str, name: &str) -> Option<usize> {
        let compatible = |key: &&usize| {
            self.games[**key]
                .systems
                .iter()
                .any(|s| s == system || (is_arcade_system(system) && is_arcade_system(s)))
        };
        let direct = self.canonical.get(name);
        for ids in [direct, self.aliases.get(name)].into_iter().flatten() {
            let mut supported = ids.iter().filter(compatible);
            if let Some(&key) = supported.next() {
                return if supported.next().is_none() {
                    Some(key)
                } else {
                    self.shared.get(name).copied()
                };
            }
        }
        match direct?.as_slice() {
            [key] => Some(*key),
            _ => self.shared.get(name).copied(),
        }
    }

    fn resolve(&self, system: &str, rom: &GameEntry) -> Option<(usize, MatchKind)> {
        let title = &rom.base_title;
        let name = normalize(title);
        if let Some(id) = self.identify(system, &name) {
            return Some((id, MatchKind::Direct));
        }
        if self.canonical.contains_key(&name) {
            return None;
        }
        if let Some(display) = &rom.display_name {
            let display = base_title(display);
            if display != *title
                && let Some(id) = self.identify(system, &normalize(&display))
            {
                return Some((id, MatchKind::Direct));
            }
        }
        if let Some(stem) = edition_title(title)
            && let Some(id) = self.identify(system, &normalize(stem))
        {
            return Some((id, MatchKind::Edition));
        }
        if let Some(number) = roman_to_arabic_suffix(&name)
            && let Some(id) = self.identify(system, &number)
        {
            return Some((id, MatchKind::Direct));
        }
        if is_arcade_system(system)
            && let Some(short) = Path::new(&rom.rom_filename)
                .file_stem()
                .and_then(|s| s.to_str())
        {
            for source in arcade_source_priority(system) {
                if let Some(&key) = self.arcade.get(source.as_str()).and_then(|m| m.get(short))
                    && shares_word(&name, &self.games[key].name)
                {
                    return Some((key, MatchKind::Direct));
                }
            }
        }
        for separator in [" - ", " / ", ": "] {
            if let Some((stem, _)) = title.split_once(separator)
                && stem.len() >= 4
                && let Some(id) = self.identify(system, &normalize(stem))
            {
                // A subtitle may denote a different installment (e.g. Holiday Lemmings).
                let kind = if numbered(stem) {
                    MatchKind::Direct
                } else {
                    MatchKind::Franchise
                };
                return Some((id, kind));
            }
        }
        None
    }

    fn memberships(&self, system: &str, roms: &[GameEntry]) -> Vec<SeriesInsert> {
        let mut seen = HashSet::with_capacity(roms.len());
        let mut matches = Vec::new();
        let mut titles = HashMap::new();
        for rom in roms {
            let title = rom.base_title.as_str();
            if title.is_empty() || !seen.insert(title) {
                continue;
            }
            if let Some((key, kind)) = self.resolve(system, rom) {
                let game = &self.games[key];
                let identified = kind != MatchKind::Franchise && !game.id.is_empty();
                matches.push((title, game, kind, identified));
                if identified {
                    titles
                        .entry(game.id.as_str())
                        .and_modify(|current: &mut &str| *current = (*current).min(title))
                        .or_insert(title);
                }
            }
        }
        let mut rows = Vec::with_capacity(matches.len());
        for (title, game, kind, identified) in matches {
            for m in &game.memberships {
                rows.push(SeriesInsert {
                    system: system.into(),
                    base_title: title.into(),
                    series_id: m.id.clone(),
                    game_id: identified.then(|| game.id.clone()),
                    edition: kind == MatchKind::Edition,
                    series_name: m.name.clone(),
                    series_order: if identified { m.order } else { None },
                    source: "wikidata".into(),
                    follows_id: if identified {
                        game.previous.id.clone()
                    } else {
                        String::new()
                    },
                    followed_by_id: if identified {
                        game.next.id.clone()
                    } else {
                        String::new()
                    },
                    follows_base_title: if identified {
                        game.previous.resolve(&titles)
                    } else {
                        None
                    },
                    followed_by_base_title: if identified {
                        game.next.resolve(&titles)
                    } else {
                        None
                    },
                });
            }
        }
        rows
    }
}

pub async fn build_wikidata_series_tuples(
    system: &str,
    roms: &[GameEntry],
) -> Result<Vec<SeriesInsert>> {
    static INDEX: OnceCell<Index> = OnceCell::const_new();
    if roms.is_empty() {
        return Ok(Vec::new());
    }
    if series_schema_outdated() {
        return Err(Error::Other("Series catalog is outdated".into()));
    }
    let index = INDEX
        .get_or_try_init(|| async {
            with_catalog(Index::load)
                .await
                .ok_or_else(|| Error::Other("Could not load series catalog".into()))
        })
        .await?;
    Ok(index.memberships(system, roms))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn series_platform_priority_and_ambiguity() {
        let mut index = Index::default();
        for system in ["nintendo_nes", "sega_smd", "nintendo_nes"] {
            index.games.push(Game {
                systems: vec![system.into()],
                ..Game::default()
            });
        }
        index.canonical.insert("match".into(), vec![0, 1]);
        assert_eq!(index.identify("nintendo_nes", "match"), Some(0));
        assert_eq!(index.identify("nintendo_gb", "match"), None);
        index.aliases.insert("match".into(), vec![2]);
        assert_eq!(index.identify("nintendo_nes", "match"), Some(0));
        index.canonical.insert("match".into(), vec![0, 2]);
        assert_eq!(index.identify("nintendo_nes", "match"), None);
        index.canonical.insert("other".into(), vec![1]);
        assert_eq!(index.identify("nintendo_nes", "other"), Some(1));
        index.aliases.insert("alias".into(), vec![1]);
        assert_eq!(index.identify("nintendo_nes", "alias"), None);
    }

    #[test]
    fn series_edition_requires_a_known_suffix() {
        assert_eq!(edition_title("game ver 1.5"), Some("game"));
        assert_eq!(edition_title("game black label"), Some("game"));
        assert_eq!(edition_title("game 2"), None);
        assert_eq!(edition_title("game ver beta"), None);
    }
}

//! Operations on the `game_alias` and `game_series` tables.

use rusqlite::{Connection, params};

use replay_control_core::error::{Error, Result};

use super::game_library::GAME_ENTRY_COLUMNS as GAME_ENTRY_COLS;
use super::game_library::region_rank_case;
use super::{AliasInsert, GameEntry, LibraryDb, SeriesInsert};

// Prefer the broadest installed franchise when a game also belongs to a subseries.
const CURRENT_SERIES: &str = "WITH canonical AS (
                SELECT ?2 AS bt
                UNION SELECT base_title FROM game_alias WHERE system = ?1 AND alias_name = ?2
            ), candidates AS (
                SELECT bt FROM canonical
                UNION SELECT alias_name FROM game_alias
                    WHERE system = ?1 AND base_title IN (SELECT bt FROM canonical)
            ),
            memberships AS (
                SELECT * FROM game_series
                WHERE system = ?1 AND base_title IN (SELECT bt FROM candidates)
            ),
            current_series AS (
                SELECT current.* FROM memberships current
                ORDER BY current.base_title = ?2 DESC,
                    (SELECT COUNT(DISTINCT other.game_id) FROM game_series other
                     WHERE other.series_id=current.series_id AND EXISTS (
                         SELECT 1 FROM game_library gl WHERE gl.system=other.system
                           AND gl.base_title=other.base_title AND gl.base_title<>'')) DESC,
                    current.series_order IS NULL, current.series_id
                LIMIT 1
            )";

impl LibraryDb {
    /// Insert or update a game alias (cross-name variant).
    pub fn upsert_alias(
        conn: &Connection,
        system: &str,
        base_title: &str,
        alias_name: &str,
        alias_region: &str,
        source: &str,
    ) -> Result<()> {
        conn.execute(
                "INSERT OR REPLACE INTO game_alias (system, base_title, alias_name, alias_region, source)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![system, base_title, alias_name, alias_region, source],
            )
            .map_err(|e| Error::Other(format!("Upsert alias failed: {e}")))?;
        Ok(())
    }

    /// Bulk insert game aliases in chunked transactions.
    ///
    /// Chunked because the LaunchBox import on a 30k-alias library used to
    /// fire the 15s `INTERACT_TIMEOUT` tripwire on slow SD storage with one
    /// monolithic transaction. `INSERT OR REPLACE` is row-idempotent so
    /// cross-batch atomicity isn't required — a power loss mid-import means
    /// the next import re-inserts cleanly.
    pub fn bulk_insert_aliases(conn: &mut Connection, aliases: &[AliasInsert]) -> Result<usize> {
        const ALIAS_BATCH: usize = 5_000;
        let mut count = 0usize;
        for chunk in aliases.chunks(ALIAS_BATCH) {
            let tx = conn
                .transaction()
                .map_err(|e| Error::Other(format!("Transaction start failed: {e}")))?;
            {
                let mut stmt = tx
                    .prepare(
                        "INSERT OR REPLACE INTO game_alias (system, base_title, alias_name, alias_region, source)
                         VALUES (?1, ?2, ?3, ?4, ?5)",
                    )
                    .map_err(|e| Error::Other(format!("Prepare bulk_insert_aliases: {e}")))?;
                for a in chunk {
                    stmt.execute(params![
                        a.system,
                        a.base_title,
                        a.alias_name,
                        a.alias_region,
                        a.source
                    ])
                    .map_err(|e| Error::Other(format!("Insert alias failed: {e}")))?;
                    count += 1;
                }
            }
            tx.commit()
                .map_err(|e| Error::Other(format!("Transaction commit failed: {e}")))?;
        }
        Ok(count)
    }

    /// Get all alias base_titles for a game, for cross-name video sharing.
    ///
    /// Given `(system, base_title)`, returns all equivalent base_titles from
    /// `game_alias`: both aliases OF this game and canonical titles this game
    /// is an alias OF. Does not include the input `base_title` itself.
    pub fn alias_base_titles(conn: &Connection, system: &str, base_title: &str) -> Vec<String> {
        let mut titles = Vec::new();

        // 1. Aliases of this game: game_alias.alias_name WHERE base_title = ?
        if let Ok(mut stmt) = conn.prepare(
            "SELECT DISTINCT alias_name FROM game_alias
             WHERE system = ?1 AND base_title = ?2 COLLATE NOCASE",
        ) && let Ok(rows) = stmt.query_map(params![system, base_title], |row| row.get(0))
        {
            for name in rows.flatten() {
                let name: String = name;
                if name.to_lowercase() != base_title.to_lowercase() {
                    titles.push(name);
                }
            }
        }

        // 2. Canonical base_title that this game is an alias of
        if let Ok(mut stmt) = conn.prepare(
            "SELECT DISTINCT base_title FROM game_alias
             WHERE system = ?1 AND alias_name = ?2 COLLATE NOCASE",
        ) && let Ok(rows) = stmt.query_map(params![system, base_title], |row| row.get(0))
        {
            for bt in rows.flatten() {
                let bt: String = bt;
                if bt.to_lowercase() != base_title.to_lowercase()
                    && !titles.iter().any(|t| t.to_lowercase() == bt.to_lowercase())
                {
                    titles.push(bt);
                }
            }
        }

        titles
    }

    /// Bulk-load every `(base_title, alias_name)` pair for one system in a
    /// single query. Enrichment uses this to build an in-memory equivalence
    /// map instead of calling [`Self::alias_base_titles`] per-ROM.
    pub fn alias_pairs_for_system(
        conn: &Connection,
        system: &str,
    ) -> Result<Vec<(String, String)>> {
        let mut stmt = conn
            .prepare("SELECT base_title, alias_name FROM game_alias WHERE system = ?1")
            .map_err(|e| Error::Other(format!("Prepare alias_pairs_for_system: {e}")))?;
        let rows = stmt
            .query_map(params![system], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })
            .map_err(|e| Error::Other(format!("Query alias_pairs_for_system: {e}")))?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(|e| Error::Other(format!("Read alias_pair: {e}")))?);
        }
        Ok(out)
    }

    // ── Game Series (Wikidata-sourced franchise data) ────────────────────

    /// Replace stale memberships, including when a catalog correction removes the last match.
    pub fn replace_system_series(
        conn: &mut Connection,
        system: &str,
        entries: &[SeriesInsert],
    ) -> Result<usize> {
        let tx = conn
            .transaction()
            .map_err(|e| Error::Other(format!("Start series refresh: {e}")))?;
        tx.execute("DELETE FROM game_series WHERE system=?1", [system])
            .map_err(|e| Error::Other(format!("Clear series: {e}")))?;
        let count = Self::bulk_insert_series(&tx, entries)?;
        tx.commit()
            .map_err(|e| Error::Other(format!("Commit series: {e}")))?;
        Ok(count)
    }

    fn bulk_insert_series(conn: &Connection, entries: &[SeriesInsert]) -> Result<usize> {
        let mut count = 0usize;
        let mut stmt=conn.prepare("INSERT OR REPLACE INTO game_series
            (system,base_title,game_id,series_id,edition,series_name,series_order,source,follows_base_title,followed_by_base_title,follows_id,followed_by_id)
            VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)")
            .map_err(|e| Error::Other(format!("Prepare series: {e}")))?;
        for row in entries {
            count += stmt
                .execute(params![
                    row.system,
                    row.base_title,
                    row.game_id,
                    row.series_id,
                    row.edition,
                    row.series_name,
                    row.series_order,
                    row.source,
                    row.follows_base_title,
                    row.followed_by_base_title,
                    row.follows_id,
                    row.followed_by_id
                ])
                .map_err(|e| Error::Other(format!("Insert series: {e}")))?;
        }
        Ok(count)
    }

    /// Find series siblings using the `game_series` table (Wikidata data).
    ///
    /// Given a game's system and base_title, find other games in the SAME series
    /// across ALL systems. Uses the `game_series` table populated from Wikidata.
    /// Release dates take precedence over series ordinals.
    pub fn wikidata_series_siblings(
        conn: &Connection,
        system: &str,
        base_title: &str,
        region_pref: &str,
        region_secondary: &str,
        limit: usize,
    ) -> Result<Vec<(GameEntry, Option<i32>)>> {
        let region_rank = region_rank_case("gl.region", 3, Some(5));
        let sql = format!(
            "{CURRENT_SERIES},
            deduped AS (
                SELECT gl.*, sg.series_order,
                    ROW_NUMBER() OVER (
                        PARTITION BY sg.game_id, CASE WHEN sg.game_id IS NULL THEN gl.base_title END, CASE WHEN gl.system GLOB 'arcade_*' THEN 'arcade' ELSE gl.system END
                        ORDER BY sg.edition, {region_rank},gl.system,gl.rom_filename
                    ) AS rn
                FROM current_series cs
                JOIN game_series sg ON sg.series_id = cs.series_id
                JOIN game_library gl ON gl.system=sg.system AND gl.base_title=sg.base_title
                WHERE gl.is_clone = 0
                  AND gl.is_translation = 0
                  AND gl.is_hack = 0
                  AND gl.is_special = 0
                  AND gl.base_title <> ''
                  AND CASE WHEN sg.game_id IS NOT NULL AND cs.game_id IS NOT NULL
                           THEN sg.game_id != cs.game_id
                           ELSE gl.base_title != ?2 COLLATE NOCASE END
            )
            SELECT {GAME_ENTRY_COLS}, series_order
            FROM deduped WHERE rn = 1
            ORDER BY {order_prefix},
                series_order IS NULL,
                series_order,
                display_name
            LIMIT ?4",
            order_prefix = super::ORDER_BY_RELEASE_DATE,
        );
        let mut stmt = conn
            .prepare(&sql)
            .map_err(|e| Error::Other(format!("Prepare wikidata_series_siblings: {e}")))?;

        let rows = stmt
            .query_map(
                params![
                    system,
                    base_title,
                    region_pref,
                    limit as i64,
                    region_secondary
                ],
                |row| {
                    let entry = Self::row_to_game_entry(row)?;
                    // By name, not index — robust to GAME_ENTRY_COLUMNS changes.
                    let order: Option<i32> = row.get("series_order")?;
                    Ok((entry, order))
                },
            )
            .map_err(|e| Error::Other(format!("Query wikidata_series_siblings: {e}")))?;

        Ok(rows.flatten().collect())
    }

    pub fn has_wikidata_series(conn: &Connection, system: &str, base_title: &str) -> bool {
        Self::lookup_series_name(conn, system, base_title).is_some()
    }

    /// Get the series name for a game (or any of its aliases).
    ///
    /// Direct matches on `base_title` are preferred over alias-resolved ones so
    /// callers get the same answer for an aliased input as they would for the
    /// canonical.
    pub fn lookup_series_name(conn: &Connection, system: &str, base_title: &str) -> Option<String> {
        conn.query_row(
            &format!("{CURRENT_SERIES} SELECT series_name FROM current_series"),
            params![system, base_title],
            |row| row.get::<_, String>(0),
        )
        .ok()
    }

    /// Get sequel/prequel chain info for a game.
    ///
    /// Returns the predecessor and successor titles, optional `GameEntry` for each
    /// (if the linked game is in the library), the current game's series position,
    /// and the max position in the series (for "N of M" display).
    ///
    /// Strategy: first try explicit P155/P156 sequel links (`follows_base_title`,
    /// `followed_by_base_title`). If none exist, fall back to ordinal-based prev/next
    /// using `series_order` (find games with order N-1 and N+1 in the same series).
    pub fn sequel_info(
        conn: &Connection,
        system: &str,
        base_title: &str,
        region_pref: &str,
        region_secondary: &str,
    ) -> Result<SequelChainInfo> {
        // Prefer the numbered subseries for navigation within the selected franchise.
        let row = conn.query_row(
            &format!(
                "{CURRENT_SERIES}
                SELECT m.follows_base_title, m.followed_by_base_title, m.series_order,
                       m.series_id, m.follows_id, m.followed_by_id
                FROM current_series cs JOIN memberships m
                    ON m.base_title=cs.base_title AND m.series_name=cs.series_name
                ORDER BY m.series_order IS NULL, m.series_id != cs.series_id, m.series_id
                LIMIT 1"
            ),
            params![system, base_title],
            |row| {
                Ok((
                    row.get::<_, Option<String>>(0)?,
                    row.get::<_, Option<String>>(1)?,
                    row.get::<_, Option<i32>>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, String>(5)?,
                ))
            },
        );

        let (follows_title, followed_by_title, series_order, series_id, previous_id, next_id) =
            match row {
                Ok(data) => data,
                Err(_) => return Ok(SequelChainInfo::default()),
            };

        // Treat empty strings as None (SQLite stores '' not NULL for unpopulated columns).
        let follows_title = follows_title.filter(|s| !s.is_empty());
        let followed_by_title = followed_by_title.filter(|s| !s.is_empty());
        let has_explicit_links = follows_title.is_some() || followed_by_title.is_some();

        // Step 2: Get max series_order for "N of M" position display.
        let series_max_order = if series_order.is_some() {
            conn.query_row(
                "SELECT MAX(series_order) FROM game_series
                     WHERE series_id = ?1 AND series_order IS NOT NULL",
                params![series_id],
                |row| row.get::<_, Option<i32>>(0),
            )
            .ok()
            .flatten()
        } else {
            None
        };

        if has_explicit_links {
            // Use explicit P155/P156 sequel links.
            let follows_entry =
                Self::find_best_rom(conn, &previous_id, system, region_pref, region_secondary);
            let followed_by_entry =
                Self::find_best_rom(conn, &next_id, system, region_pref, region_secondary);

            Ok(SequelChainInfo {
                follows_title,
                follows_entry,
                followed_by_title,
                followed_by_entry,
                series_order,
                series_max_order,
            })
        } else if let Some(order) = series_order {
            // Fallback: synthesize prev/next from series_order (N-1, N+1).
            // Search across all systems for the adjacent ordinals.
            let prev = Self::find_series_neighbor(
                conn,
                &series_id,
                order - 1,
                system,
                region_pref,
                region_secondary,
            );
            let next = Self::find_series_neighbor(
                conn,
                &series_id,
                order + 1,
                system,
                region_pref,
                region_secondary,
            );

            if prev.is_none() && next.is_none() {
                return Ok(SequelChainInfo::default());
            }

            let (follows_title, follows_entry) = match prev {
                Some((title, entry)) => (Some(title), entry),
                None => (None, None),
            };
            let (followed_by_title, followed_by_entry) = match next {
                Some((title, entry)) => (Some(title), entry),
                None => (None, None),
            };

            Ok(SequelChainInfo {
                follows_title,
                follows_entry,
                followed_by_title,
                followed_by_entry,
                series_order: Some(order),
                series_max_order,
            })
        } else {
            Ok(SequelChainInfo::default())
        }
    }

    /// Find a game in the same series with a specific ordinal, for ordinal-based prev/next.
    ///
    /// Returns `Some((display_title, Option<GameEntry>))` — the title is always present,
    /// the GameEntry only if the game is in the user's library.
    fn find_series_neighbor(
        conn: &Connection,
        series_id: &str,
        target_order: i32,
        preferred_system: &str,
        region_pref: &str,
        region_secondary: &str,
    ) -> Option<(String, Option<GameEntry>)> {
        if target_order < 1 {
            return None;
        }
        // Find a game_series entry with this ordinal, preferring the same system.
        let (base_title, id): (String, String) = conn
            .query_row(
                "SELECT base_title,game_id FROM game_series
                 WHERE series_id = ?1 AND series_order = ?2 AND game_id IS NOT NULL
                 ORDER BY CASE WHEN system = ?3 THEN 0 ELSE 1 END, edition, system, base_title
                 LIMIT 1",
                params![series_id, target_order, preferred_system],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .ok()?;

        let entry = Self::find_best_rom(conn, &id, preferred_system, region_pref, region_secondary);
        // Use display_name from the entry if available, otherwise the base_title.
        let display = entry
            .as_ref()
            .and_then(|e| e.display_name.clone())
            .unwrap_or_else(|| base_title.clone());
        Some((display, entry))
    }

    /// Find the best ROM for a Wikidata game, preferring a specific system and region.
    fn find_best_rom(
        conn: &Connection,
        game_id: &str,
        preferred_system: &str,
        region_pref: &str,
        region_secondary: &str,
    ) -> Option<GameEntry> {
        if game_id.is_empty() {
            return None;
        }
        // Falls back to clones if no original exists (common for arcade games
        // where the Wikidata title matches a regional clone, not the parent ROM).
        let region_rank = region_rank_case("region", 3, Some(4));
        let sql = format!(
            "SELECT {GAME_ENTRY_COLS}
                 FROM game_library
                 WHERE base_title <> ''
                   AND (system,base_title) IN (SELECT system,base_title FROM game_series WHERE game_id=?1)
                   AND is_translation = 0 AND is_hack = 0 AND is_special = 0
                 ORDER BY
                     is_clone ASC,
                     CASE WHEN system = ?2 THEN 0 ELSE 1 END,
                     {region_rank}, system, rom_filename
                 LIMIT 1"
        );
        conn.query_row(
            &sql,
            params![game_id, preferred_system, region_pref, region_secondary],
            Self::row_to_game_entry,
        )
        .ok()
    }
}

/// Sequel/prequel chain info for a game.
#[derive(Debug, Clone, Default)]
pub struct SequelChainInfo {
    /// Title of the preceding game (for display). `None` if no predecessor.
    pub follows_title: Option<String>,
    /// The predecessor's library entry, if it exists in the user's library.
    pub follows_entry: Option<GameEntry>,
    /// Title of the following game (for display). `None` if no successor.
    pub followed_by_title: Option<String>,
    /// The successor's library entry, if it exists in the user's library.
    pub followed_by_entry: Option<GameEntry>,
    /// Current game's position in the series (P1545 ordinal).
    pub series_order: Option<i32>,
    /// Max position in the series (for "N of M" display).
    pub series_max_order: Option<i32>,
}

#[cfg(test)]
mod tests {
    use super::super::tests::*;
    use super::super::{LibraryDb, SeriesInsert};

    #[test]
    fn series_distinguishes_regional_numbering_from_ports() {
        let (mut conn, _dir) = open_temp_db();
        let ii = "final fantasy ii";
        let iv = "final fantasy iv";
        for (system, title, id) in [
            ("nes", ii, "Q921957"),
            ("snes", ii, "Q911226"),
            ("gba", iv, "Q911226"),
        ] {
            let mut rom = make_game_entry(system, "game.rom", false);
            rom.base_title = title.into();
            LibraryDb::save_system_entries(&mut conn, system, &[rom], None).unwrap();
            let row = SeriesInsert {
                system: system.into(),
                base_title: title.into(),
                game_id: Some(id.into()),
                series_id: "Q99".into(),
                series_name: "Final Fantasy".into(),
                edition: false,
                series_order: None,
                source: "wikidata".into(),
                follows_id: String::new(),
                followed_by_id: String::new(),
                follows_base_title: None,
                followed_by_base_title: None,
            };
            LibraryDb::replace_system_series(&mut conn, system, &[row]).unwrap();
        }
        let ports = |system, title| {
            LibraryDb::cross_system_availability(&conn, system, title, "usa", 10).unwrap()
        };
        assert!(ports("nes", ii).is_empty());
        assert_eq!(ports("snes", ii)[0].system, "gba");
        assert_eq!(ports("gba", iv)[0].system, "snes");
        for (system, other) in [("nes", "snes"), ("snes", "nes")] {
            let matches =
                LibraryDb::wikidata_series_siblings(&conn, system, ii, "usa", "", 20).unwrap();
            assert!(matches.iter().any(|(game, _)| game.system == other));
        }
        LibraryDb::clear_system_game_library(&conn, "nes").unwrap();
        assert!(!LibraryDb::has_wikidata_series(&conn, "nes", ii));
    }

    #[test]
    fn series_prefers_distinct_installments_and_keeps_unclassified_fallbacks() {
        let (mut conn, _dir) = open_temp_db();
        let system = "arcade_mame";
        let games: Vec<_> = [
            "original",
            "second",
            "second black label",
            "unknown",
            "other",
            "alias",
        ]
        .into_iter()
        .map(|title| {
            let mut game = make_game_entry(system, &format!("{title}.zip"), false);
            game.base_title = title.into();
            game.series_key = "example".into();
            game
        })
        .collect();
        LibraryDb::save_system_entries(&mut conn, system, &games, None).unwrap();
        let membership = |game: usize, id: &str, family: &str| SeriesInsert {
            system: system.into(),
            base_title: games[game].base_title.clone(),
            series_id: family.into(),
            series_name: family.into(),
            game_id: Some(id.into()),
            edition: game == 2,
            series_order: None,
            source: "wikidata".into(),
            follows_id: String::new(),
            followed_by_id: String::new(),
            follows_base_title: None,
            followed_by_base_title: None,
        };
        let rows = [
            membership(0, "Q1", "Q8"),
            membership(0, "Q1", "Q9"),
            membership(1, "Q2", "Q9"),
            membership(2, "Q2", "Q9"),
            membership(4, "Q3", "Q7"),
        ];
        LibraryDb::replace_system_series(&mut conn, system, &rows).unwrap();
        LibraryDb::upsert_alias(&conn, system, "original", "alias", "", "test").unwrap();
        let (siblings, name) =
            LibraryDb::related_series(&conn, system, "original", "example", "usa", "", 20).unwrap();
        assert_eq!(name, "Q9");
        assert_eq!(
            siblings
                .iter()
                .map(|game| game.base_title.as_str())
                .collect::<Vec<_>>(),
            ["second", "unknown"]
        );
        LibraryDb::replace_system_series(&mut conn, system, &[]).unwrap();
        assert!(!LibraryDb::has_wikidata_series(&conn, system, "original"));
    }

    #[test]
    fn series_uses_franchise_for_suggestions_and_subseries_for_position() {
        let (mut conn, _dir) = open_temp_db();
        let system = "nintendo_nes";
        let games = ["first", "second", "spinoff"].map(|title| {
            let mut game = make_game_entry(system, &format!("{title}.nes"), false);
            game.base_title = title.into();
            game
        });
        LibraryDb::save_system_entries(&mut conn, system, &games, None).unwrap();
        let membership = |i: usize, series: &str, order| SeriesInsert {
            system: system.into(),
            base_title: games[i].base_title.clone(),
            series_id: series.into(),
            series_name: "Example".into(),
            game_id: Some(format!("Q{i}")),
            series_order: order,
            edition: false,
            source: "wikidata".into(),
            follows_id: String::new(),
            followed_by_id: String::new(),
            follows_base_title: None,
            followed_by_base_title: None,
        };
        let rows = [
            membership(0, "Q8", Some(1)),
            membership(1, "Q8", Some(2)),
            membership(0, "Q9", None),
            membership(1, "Q9", None),
            membership(2, "Q9", None),
        ];
        LibraryDb::replace_system_series(&mut conn, system, &rows).unwrap();
        let siblings =
            LibraryDb::wikidata_series_siblings(&conn, system, "second", "usa", "", 20).unwrap();
        assert_eq!(siblings.len(), 2);
        let info = LibraryDb::sequel_info(&conn, system, "second", "usa", "").unwrap();
        assert_eq!(info.series_order, Some(2));
        assert_eq!(info.follows_entry.unwrap().base_title, "first");
    }

    #[test]
    fn series_via_alias_finds_siblings() {
        let (mut conn, _dir) = open_temp_db();

        // "hoshi no kirby super deluxe" is an alias for "kirby super star".
        // Only "kirby super star" has a game_series entry.
        let mut kirby_jp = make_game_entry("nintendo_snes", "Hoshi no Kirby (J).sfc", false);
        kirby_jp.base_title = "hoshi no kirby super deluxe".into();
        let mut kirby_us = make_game_entry("nintendo_snes", "Kirby Super Star (USA).sfc", false);
        kirby_us.base_title = "kirby super star".into();
        let mut kirby3 = make_game_entry("nintendo_snes", "Kirby's Dream Land 3 (USA).sfc", false);
        kirby3.base_title = "kirby's dream land 3".into();

        super::super::LibraryDb::save_system_entries(
            &mut conn,
            "nintendo_snes",
            &[kirby_jp, kirby_us, kirby3],
            None,
        )
        .unwrap();

        // Insert alias: hoshi no kirby super deluxe -> kirby super star
        super::super::LibraryDb::upsert_alias(
            &conn,
            "nintendo_snes",
            "kirby super star",
            "hoshi no kirby super deluxe",
            "japan",
            "test",
        )
        .unwrap();

        // Insert series entries for the canonical titles only.
        super::super::LibraryDb::bulk_insert_series(
            &conn,
            &[
                SeriesInsert {
                    system: "nintendo_snes".into(),
                    base_title: "kirby super star".into(),
                    game_id: Some("Q1".into()),
                    series_id: "Q99".into(),
                    edition: false,
                    series_name: "Kirby".into(),
                    series_order: Some(1),
                    source: "wikidata".into(),
                    follows_id: String::new(),
                    followed_by_id: String::new(),
                    follows_base_title: None,
                    followed_by_base_title: None,
                },
                SeriesInsert {
                    system: "nintendo_snes".into(),
                    base_title: "kirby's dream land 3".into(),
                    game_id: Some("Q2".into()),
                    series_id: "Q99".into(),
                    edition: false,
                    series_name: "Kirby".into(),
                    series_order: Some(2),
                    source: "wikidata".into(),
                    follows_id: String::new(),
                    followed_by_id: String::new(),
                    follows_base_title: None,
                    followed_by_base_title: None,
                },
            ],
        )
        .unwrap();

        // Query siblings for the aliased title — should find Kirby series.
        let siblings = super::super::LibraryDb::wikidata_series_siblings(
            &conn,
            "nintendo_snes",
            "hoshi no kirby super deluxe",
            "usa",
            "",
            20,
        )
        .unwrap();

        let titles: Vec<&str> = siblings
            .iter()
            .map(|(e, _)| e.base_title.as_str())
            .collect();
        assert!(
            titles.contains(&"kirby's dream land 3"),
            "Should find series siblings via alias. Got: {titles:?}",
        );

        // has_wikidata_series should also work via alias.
        assert!(
            super::super::LibraryDb::has_wikidata_series(
                &conn,
                "nintendo_snes",
                "hoshi no kirby super deluxe"
            ),
            "has_wikidata_series should return true for aliased game"
        );

        // lookup_series_name should also work via alias.
        let series = super::super::LibraryDb::lookup_series_name(
            &conn,
            "nintendo_snes",
            "hoshi no kirby super deluxe",
        );
        assert_eq!(series.as_deref(), Some("Kirby"));
    }

    #[test]
    fn series_siblings_excludes_current_game() {
        let (mut conn, _dir) = open_temp_db();

        // Create game_library entries for Final Fight on two systems.
        let mut ff_arcade = make_game_entry("arcade_fbneo", "ffight.zip", false);
        ff_arcade.base_title = "final fight".into();
        let mut ff_snes = make_game_entry("nintendo_snes", "Final Fight (USA).sfc", false);
        ff_snes.base_title = "final fight".into();
        let mut ff2 = make_game_entry("nintendo_snes", "Final Fight 2 (USA).sfc", false);
        ff2.base_title = "final fight 2".into();

        super::super::LibraryDb::save_system_entries(&mut conn, "arcade_fbneo", &[ff_arcade], None)
            .unwrap();
        super::super::LibraryDb::save_system_entries(
            &mut conn,
            "nintendo_snes",
            &[ff_snes, ff2],
            None,
        )
        .unwrap();

        // Populate game_series for all three games.
        super::super::LibraryDb::bulk_insert_series(
            &conn,
            &[
                SeriesInsert {
                    system: "arcade_fbneo".into(),
                    base_title: "final fight".into(),
                    game_id: Some("Q3".into()),
                    series_id: "Q99".into(),
                    edition: false,
                    series_name: "Final Fight".into(),
                    series_order: Some(1),
                    source: "wikidata".into(),
                    follows_id: String::new(),
                    followed_by_id: String::new(),
                    follows_base_title: None,
                    followed_by_base_title: None,
                },
                SeriesInsert {
                    system: "nintendo_snes".into(),
                    base_title: "final fight".into(),
                    game_id: Some("Q3".into()),
                    series_id: "Q99".into(),
                    edition: false,
                    series_name: "Final Fight".into(),
                    series_order: Some(1),
                    source: "wikidata".into(),
                    follows_id: String::new(),
                    followed_by_id: String::new(),
                    follows_base_title: None,
                    followed_by_base_title: None,
                },
                SeriesInsert {
                    system: "nintendo_snes".into(),
                    base_title: "final fight 2".into(),
                    game_id: Some("Q4".into()),
                    series_id: "Q99".into(),
                    edition: false,
                    series_name: "Final Fight".into(),
                    series_order: Some(2),
                    source: "wikidata".into(),
                    follows_id: String::new(),
                    followed_by_id: String::new(),
                    follows_base_title: None,
                    followed_by_base_title: None,
                },
            ],
        )
        .unwrap();

        // Query siblings for arcade Final Fight.
        let siblings = super::super::LibraryDb::wikidata_series_siblings(
            &conn,
            "arcade_fbneo",
            "final fight",
            "usa",
            "",
            20,
        )
        .unwrap();

        let sibling_titles: Vec<&str> = siblings
            .iter()
            .map(|(e, _)| e.base_title.as_str())
            .collect();

        // "final fight 2" should appear as a sibling.
        assert!(
            sibling_titles.contains(&"final fight 2"),
            "Final Fight 2 should be a series sibling. Got: {:?}",
            sibling_titles
        );

        // Same-title ports belong in "Also Available On", not "More from Series".
        let snes_ff = siblings
            .iter()
            .find(|(e, _)| e.base_title == "final fight" && e.system == "nintendo_snes");
        assert!(
            snes_ff.is_none(),
            "Final Fight on SNES should not appear in arcade FF's series. Got: {:?}",
            sibling_titles
        );

        // "final fight" on arcade (the current game itself) must NOT appear.
        let arcade_ff = siblings
            .iter()
            .find(|(e, _)| e.base_title == "final fight" && e.system == "arcade_fbneo");
        assert!(
            arcade_ff.is_none(),
            "Current game (arcade final fight) must not appear in its own series. Got: {:?}",
            sibling_titles
        );
    }

    #[test]
    fn bulk_insert_series_large_system() {
        let (mut conn, _dir) = open_temp_db();
        let row_count = 5003;
        let entries: Vec<_> = (0..row_count)
            .map(|i| SeriesInsert {
                system: "nintendo_snes".into(),
                base_title: format!("game {i}"),
                game_id: Some(format!("Q{i}")),
                series_id: "Q99".into(),
                edition: false,
                series_name: "Batch Test".into(),
                series_order: Some(i as i32),
                source: "test".into(),
                follows_id: String::new(),
                followed_by_id: String::new(),
                follows_base_title: None,
                followed_by_base_title: None,
            })
            .collect();

        let inserted =
            super::super::LibraryDb::replace_system_series(&mut conn, "nintendo_snes", &entries)
                .unwrap();
        assert_eq!(inserted, row_count);

        let count: usize = conn
            .query_row("SELECT COUNT(*) FROM game_series", [], |r| {
                r.get::<_, i64>(0).map(|v| v as usize)
            })
            .unwrap();
        assert_eq!(count, row_count);
        super::super::LibraryDb::replace_system_series(&mut conn, "nintendo_snes", &[]).unwrap();
        assert!(!super::super::LibraryDb::has_wikidata_series(
            &conn,
            "nintendo_snes",
            "game 1"
        ));
    }
}

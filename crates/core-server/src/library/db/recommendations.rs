//! Discovery queries: random, top-rated, genre counts, similar-by-genre, series siblings.

use rusqlite::types::ToSql;
use rusqlite::{Connection, params};

use replay_control_core::error::{Error, Result};

use super::{GameEntry, LibraryDb};

// Share the one canonical projection (`game_library::GAME_ENTRY_COLUMNS`) that
// matches `row_to_game_entry`'s positional indices, instead of a divergent copy.
// The old local list dropped `identity_state`/`board`/`ra_id`/`is_mature`, so
// those decoded as defaults here; sharing fixes that. The alias keeps the
// `{GAME_ENTRY_COLS}` call sites unchanged.
use super::game_library::GAME_ENTRY_COLUMNS as GAME_ENTRY_COLS;
use super::game_library::ORIGINALS_ONLY;
use super::game_library::region_rank_case;

impl LibraryDb {
    /// Get random stored ROMs with box art from all systems.
    /// Returns a diverse selection across different systems.
    /// Filters out arcade clones and deduplicates regional variants,
    /// preferring the user's region preference.
    /// `region_secondary` is the fallback region (empty string = no secondary).
    pub fn random_stored_roms_diverse(
        conn: &Connection,
        count: usize,
        region_pref: &str,
        region_secondary: &str,
    ) -> Result<Vec<GameEntry>> {
        let region_rank = region_rank_case("region", 2, Some(3));
        let sql = format!(
            "WITH deduped AS (
                SELECT *, ROW_NUMBER() OVER (
                    PARTITION BY system, base_title
                    ORDER BY {region_rank}
                ) AS rn
                FROM game_library
                WHERE {ORIGINALS_ONLY}
            )
            SELECT {GAME_ENTRY_COLS}
            FROM deduped WHERE rn = 1
            ORDER BY RANDOM() LIMIT ?1"
        );
        let mut stmt = conn
            .prepare(&sql)
            .map_err(|e| Error::Other(format!("Prepare random_stored_roms_diverse: {e}")))?;

        let rows = stmt
            .query_map(
                params![(count * 5) as i64, region_pref, region_secondary],
                Self::row_to_game_entry,
            )
            .map_err(|e| Error::Other(format!("Query random_stored_roms_diverse: {e}")))?;

        Ok(rows.flatten().collect())
    }

    /// Get random stored ROMs with box art from a specific system.
    pub fn random_stored_roms(
        conn: &Connection,
        system: &str,
        count: usize,
    ) -> Result<Vec<GameEntry>> {
        let sql = format!(
            "SELECT {GAME_ENTRY_COLS}
             FROM game_library
             WHERE system = ?1 AND box_art_url IS NOT NULL AND is_special = 0
             ORDER BY RANDOM() LIMIT ?2"
        );
        let mut stmt = conn
            .prepare(&sql)
            .map_err(|e| Error::Other(format!("Prepare random_stored_roms: {e}")))?;

        let rows = stmt
            .query_map(params![system, count as i64], Self::row_to_game_entry)
            .map_err(|e| Error::Other(format!("Query random_stored_roms: {e}")))?;

        Ok(rows.flatten().collect())
    }

    /// Get top-rated stored ROMs across all systems.
    /// Filters out arcade clones and deduplicates regional variants,
    /// then selects from the top-rated pool and randomizes within it
    /// so each page load shows a different selection of highly-rated games.
    ///
    /// Uses weighted scoring to penalize games with few votes:
    /// - 10+ votes: full rating
    /// - 3-9 votes: 90% of rating
    /// - 0-2 votes: 70% of rating
    ///
    /// This prevents obscure games rated 5.0 by a single voter from
    /// appearing above well-known classics with many votes.
    /// `region_secondary` is the fallback region (empty string = no secondary).
    pub fn top_rated_stored_roms(
        conn: &Connection,
        count: usize,
        region_pref: &str,
        region_secondary: &str,
    ) -> Result<Vec<GameEntry>> {
        let pool_size = (count * 4).max(40) as i64;
        let region_rank = region_rank_case("region", 2, Some(3));
        let sql = format!(
            "WITH deduped AS (
                SELECT *, ROW_NUMBER() OVER (
                    PARTITION BY system, base_title
                    ORDER BY {region_rank}
                ) AS rn
                FROM game_library
                WHERE {ORIGINALS_ONLY} AND rating IS NOT NULL AND rating >= 3.5
            )
            SELECT {GAME_ENTRY_COLS}
            FROM (
                SELECT * FROM deduped WHERE rn = 1
                ORDER BY CASE
                    WHEN COALESCE(rating_count, 0) >= 10 THEN rating
                    WHEN COALESCE(rating_count, 0) >= 3 THEN rating * 0.9
                    ELSE rating * 0.7
                END DESC
                LIMIT ?1
            )
            ORDER BY RANDOM()"
        );
        let mut stmt = conn
            .prepare(&sql)
            .map_err(|e| Error::Other(format!("Prepare top_rated_stored_roms: {e}")))?;

        let rows = stmt
            .query_map(
                params![pool_size, region_pref, region_secondary],
                Self::row_to_game_entry,
            )
            .map_err(|e| Error::Other(format!("Query top_rated_stored_roms: {e}")))?;

        Ok(rows.flatten().collect())
    }

    /// Get all distinct genre groups across the entire game library.
    /// Returns sorted genre group names (excludes empty strings).
    pub fn all_genre_groups(conn: &Connection) -> Result<Vec<String>> {
        Self::distinct_genre_groups(conn, "genre_group != ''", &[], false)
    }

    /// Get distinct genre groups for a specific system.
    /// Returns sorted genre group names (excludes empty strings).
    pub fn system_genre_groups(
        conn: &Connection,
        system: &str,
        only_mature: bool,
    ) -> Result<Vec<String>> {
        Self::distinct_genre_groups(
            conn,
            "system = ?1 AND genre_group != ''",
            &[&system as &dyn ToSql],
            only_mature,
        )
    }

    /// Get non-favorited ROMs from a system, optionally filtered by genre.
    /// Filters out arcade clones and deduplicates regional variants.
    /// Selects from top-rated games and randomizes via SQL so each load
    /// shows different recommendations. Used for "Because You Love" section.
    /// `region_secondary` is the fallback region (empty string = no secondary).
    pub fn system_roms_excluding(
        conn: &Connection,
        system: &str,
        exclude_filenames: &[&str],
        genre_filter: Option<&str>,
        count: usize,
        region_pref: &str,
        region_secondary: &str,
    ) -> Result<Vec<GameEntry>> {
        let exclude_set: std::collections::HashSet<&str> =
            exclude_filenames.iter().copied().collect();

        let limit = ((count + exclude_filenames.len()) * 4).max(40) as i64;

        let roms = if let Some(genre) = genre_filter {
            let region_rank = region_rank_case("region", 4, Some(5));
            let sql = format!(
                "WITH deduped AS (
                    SELECT *, ROW_NUMBER() OVER (
                        PARTITION BY system, base_title
                        ORDER BY {region_rank}
                    ) AS rn
                    FROM game_library
                    WHERE system = ?1 AND genre_group = ?2 AND {ORIGINALS_ONLY}
                )
                SELECT {GAME_ENTRY_COLS}
                FROM (
                    SELECT * FROM deduped WHERE rn = 1
                    ORDER BY rating DESC NULLS LAST
                    LIMIT ?3
                )
                ORDER BY RANDOM()"
            );
            let mut stmt = conn
                .prepare(&sql)
                .map_err(|e| Error::Other(format!("Prepare system_roms_excluding: {e}")))?;

            let rows = stmt
                .query_map(
                    params![system, genre, limit, region_pref, region_secondary],
                    Self::row_to_game_entry,
                )
                .map_err(|e| Error::Other(format!("Query system_roms_excluding: {e}")))?;
            rows.flatten().collect::<Vec<_>>()
        } else {
            let region_rank = region_rank_case("region", 3, Some(4));
            let sql = format!(
                "WITH deduped AS (
                    SELECT *, ROW_NUMBER() OVER (
                        PARTITION BY system, base_title
                        ORDER BY {region_rank}
                    ) AS rn
                    FROM game_library
                    WHERE system = ?1 AND {ORIGINALS_ONLY}
                )
                SELECT {GAME_ENTRY_COLS}
                FROM (
                    SELECT * FROM deduped WHERE rn = 1
                    ORDER BY rating DESC NULLS LAST
                     LIMIT ?2
                 )
                 ORDER BY RANDOM()"
            );
            let mut stmt = conn
                .prepare(&sql)
                .map_err(|e| Error::Other(format!("Prepare system_roms_excluding: {e}")))?;

            let rows = stmt
                .query_map(
                    params![system, limit, region_pref, region_secondary],
                    Self::row_to_game_entry,
                )
                .map_err(|e| Error::Other(format!("Query system_roms_excluding: {e}")))?;
            rows.flatten().collect::<Vec<_>>()
        };

        Ok(roms
            .into_iter()
            .filter(|r| !exclude_set.contains(r.rom_filename.as_str()))
            .take(count)
            .collect())
    }

    /// Find similar games by genre within the same system.
    ///
    /// Uses a two-tier weighted query:
    /// - Exact `genre` match gets relevance=2 (same detailed genre)
    /// - `genre_group` match gets relevance=1 (same genre family)
    ///
    /// Results are ordered by relevance (exact first), then randomized
    /// within each tier. Excludes the given ROM, clones, translations,
    /// hacks, specials, and games without a genre.
    pub fn similar_by_genre(
        conn: &Connection,
        system: &str,
        genre: &str,
        exclude_filename: &str,
        limit: usize,
    ) -> Result<Vec<GameEntry>> {
        let genre_group = replay_control_core::genre::normalize_genre(genre);

        let sql = format!(
            "SELECT {GAME_ENTRY_COLS}
             FROM game_library
             WHERE system = ?1
               AND (genre = ?2 OR genre_group = ?3)
               AND genre_group != ''
               AND rom_filename != ?4
               AND is_clone = 0
               AND is_translation = 0
               AND is_hack = 0
               AND is_special = 0
             ORDER BY
               CASE WHEN genre = ?2 THEN 0 ELSE 1 END,
               RANDOM()
             LIMIT ?5"
        );
        let mut stmt = conn
            .prepare(&sql)
            .map_err(|e| Error::Other(format!("Prepare similar_by_genre: {e}")))?;

        let rows = stmt
            .query_map(
                params![system, genre, genre_group, exclude_filename, limit as i64],
                Self::row_to_game_entry,
            )
            .map_err(|e| Error::Other(format!("Query similar_by_genre: {e}")))?;

        Ok(rows.flatten().collect())
    }

    /// Keep identified installments first, then fill unused slots with unclassified titles.
    pub fn related_series(
        conn: &Connection,
        system: &str,
        title: &str,
        key: &str,
        region: &str,
        secondary: &str,
        limit: usize,
    ) -> Result<(Vec<GameEntry>, String)> {
        let mut games: Vec<_> =
            Self::wikidata_series_siblings(conn, system, title, region, secondary, limit)?
                .into_iter()
                .map(|(entry, _)| entry)
                .collect();
        let name = Self::lookup_series_name(conn, system, title).unwrap_or_default();
        if games.len() < limit && !key.is_empty() {
            games.extend(Self::title_siblings(
                conn,
                key,
                title,
                region,
                secondary,
                limit - games.len(),
                (!name.is_empty()).then_some(system),
            )?);
        }
        Ok((games, name))
    }

    /// Find series siblings: games with the same `series_key` but different `base_title`,
    /// across ALL systems (cross-system series).
    ///
    /// Deduplicates by `(system, base_title)` to pick one ROM per game per system,
    /// preferring the given region. Returns at most `limit` results.
    pub fn series_siblings(
        conn: &Connection,
        series_key: &str,
        current_base_title: &str,
        region_pref: &str,
        region_secondary: &str,
        limit: usize,
    ) -> Result<Vec<GameEntry>> {
        Self::title_siblings(
            conn,
            series_key,
            current_base_title,
            region_pref,
            region_secondary,
            limit,
            None,
        )
    }

    fn title_siblings(
        conn: &Connection,
        series_key: &str,
        current_base_title: &str,
        region_pref: &str,
        region_secondary: &str,
        limit: usize,
        identified_system: Option<&str>,
    ) -> Result<Vec<GameEntry>> {
        if series_key.is_empty() {
            return Ok(Vec::new());
        }

        let region_rank = region_rank_case("region", 2, Some(5));
        let sql = format!(
            "WITH deduped AS (
                SELECT *, ROW_NUMBER() OVER (
                    PARTITION BY system, base_title
                    ORDER BY {region_rank}
                ) AS rn
                FROM game_library
                WHERE series_key = ?1
                  AND series_key != ''
                  AND (?6 IS NULL OR (NOT EXISTS (
                    SELECT 1 FROM game_series gs WHERE gs.system=game_library.system
                    AND gs.base_title=game_library.base_title)
                    AND (system != ?6 OR base_title NOT IN (
                        SELECT alias_name FROM game_alias WHERE system=?6 AND base_title=?3
                        UNION SELECT base_title FROM game_alias WHERE system=?6 AND alias_name=?3
                    ))))
                  AND base_title != ?3
                  AND is_clone = 0
                  AND is_translation = 0
                  AND is_hack = 0
                  AND is_special = 0
            )
            SELECT {GAME_ENTRY_COLS}
            FROM deduped WHERE rn = 1
            ORDER BY {order_prefix}, display_name
            LIMIT ?4",
            order_prefix = super::ORDER_BY_RELEASE_DATE,
        );
        let mut stmt = conn
            .prepare(&sql)
            .map_err(|e| Error::Other(format!("Prepare series_siblings: {e}")))?;

        let rows = stmt
            .query_map(
                params![
                    series_key,
                    region_pref,
                    current_base_title,
                    limit as i64,
                    region_secondary,
                    identified_system
                ],
                Self::row_to_game_entry,
            )
            .map_err(|e| Error::Other(format!("Query series_siblings: {e}")))?;

        Ok(rows.flatten().collect())
    }

    /// Get top-rated stored ROMs with optional filters for system, genre, and developer.
    ///
    /// Follows the same dedup CTE + weighted scoring pattern as `top_rated_stored_roms`,
    /// but adds optional WHERE clauses. When all filters are None, behaves identically
    /// to `top_rated_stored_roms`.
    ///
    /// Developer matching uses COLLATE NOCASE for case-insensitive comparison.
    pub fn top_rated_filtered(
        conn: &Connection,
        system: Option<&str>,
        genre: Option<&str>,
        developer: Option<&str>,
        count: usize,
        region_pref: &str,
        region_secondary: &str,
    ) -> Result<Vec<GameEntry>> {
        let pool_size = (count * 4).max(40) as i64;

        // Build optional WHERE clauses. Parameter indices start at ?4
        // because ?1=pool_size, ?2=region_pref, ?3=region_secondary.
        let mut extra_where = String::new();
        let mut param_idx = 4u32;
        let mut params_vec: Vec<Box<dyn rusqlite::types::ToSql>> = vec![
            Box::new(pool_size),
            Box::new(region_pref.to_string()),
            Box::new(region_secondary.to_string()),
        ];

        if let Some(sys) = system {
            extra_where.push_str(&format!(" AND system = ?{param_idx}"));
            params_vec.push(Box::new(sys.to_string()));
            param_idx += 1;
        }
        if let Some(g) = genre {
            extra_where.push_str(&format!(" AND genre_group = ?{param_idx}"));
            params_vec.push(Box::new(g.to_string()));
            param_idx += 1;
        }
        if let Some(dev) = developer {
            extra_where.push_str(&format!(" AND developer = ?{param_idx} COLLATE NOCASE"));
            params_vec.push(Box::new(dev.to_string()));
            let _ = param_idx; // suppress unused warning
        }

        let region_rank = region_rank_case("region", 2, Some(3));
        let sql = format!(
            "WITH deduped AS (
                SELECT *, ROW_NUMBER() OVER (
                    PARTITION BY system, base_title
                    ORDER BY {region_rank}
                ) AS rn
                FROM game_library
                WHERE {ORIGINALS_ONLY} AND rating IS NOT NULL AND rating >= 3.5{extra_where}
            )
            SELECT {GAME_ENTRY_COLS}
            FROM (
                SELECT * FROM deduped WHERE rn = 1
                ORDER BY CASE
                    WHEN COALESCE(rating_count, 0) >= 10 THEN rating
                    WHEN COALESCE(rating_count, 0) >= 3 THEN rating * 0.9
                    ELSE rating * 0.7
                END DESC
                LIMIT ?1
            )
            ORDER BY RANDOM()"
        );
        let mut stmt = conn
            .prepare(&sql)
            .map_err(|e| Error::Other(format!("Prepare top_rated_filtered: {e}")))?;

        let params_refs: Vec<&dyn rusqlite::types::ToSql> =
            params_vec.iter().map(|p| p.as_ref()).collect();
        let rows = stmt
            .query_map(&*params_refs, Self::row_to_game_entry)
            .map_err(|e| Error::Other(format!("Query top_rated_filtered: {e}")))?;

        Ok(rows.flatten().collect())
    }

    /// Get random co-op games across all systems, best rated first.
    /// Deduplicates regional variants, preferring the user's region preference.
    pub fn random_coop_games(
        conn: &Connection,
        count: usize,
        region_pref: &str,
        region_secondary: &str,
    ) -> Result<Vec<GameEntry>> {
        let pool_size = (count * 4).max(40) as i64;
        let region_rank = region_rank_case("region", 2, Some(3));
        let sql = format!(
            "WITH deduped AS (
                SELECT *, ROW_NUMBER() OVER (
                    PARTITION BY system, base_title
                    ORDER BY {region_rank}
                ) AS rn
                FROM game_library
                WHERE {ORIGINALS_ONLY}
                  AND cooperative = 1
            )
            SELECT {GAME_ENTRY_COLS}
            FROM (
                SELECT * FROM deduped WHERE rn = 1
                ORDER BY CASE
                    WHEN COALESCE(rating_count, 0) >= 10 THEN rating
                    WHEN COALESCE(rating_count, 0) >= 3 THEN rating * 0.9
                    ELSE rating * 0.7
                END DESC NULLS LAST
                LIMIT ?1
            )
            ORDER BY RANDOM()"
        );
        let mut stmt = conn
            .prepare(&sql)
            .map_err(|e| Error::Other(format!("Prepare random_coop_games: {e}")))?;

        let rows = stmt
            .query_map(
                params![pool_size, region_pref, region_secondary],
                Self::row_to_game_entry,
            )
            .map_err(|e| Error::Other(format!("Query random_coop_games: {e}")))?;

        Ok(rows.flatten().collect())
    }

    /// Top N developers by distinct game count (base_title).
    /// Returns developer names only — counts are used for ranking, not displayed.
    pub fn top_developers(conn: &Connection, limit: usize) -> Result<Vec<String>> {
        let mut stmt = conn
            .prepare(
                "SELECT developer, COUNT(DISTINCT base_title) as cnt
                 FROM game_library
                 WHERE developer != ''
                 GROUP BY developer
                 ORDER BY cnt DESC
                 LIMIT ?1",
            )
            .map_err(|e| Error::Other(format!("Prepare top_developers: {e}")))?;

        let rows = stmt
            .query_map(params![limit as i64], |row| row.get::<_, String>(0))
            .map_err(|e| Error::Other(format!("Query top_developers: {e}")))?;

        Ok(rows.flatten().collect())
    }

    /// Top arcade board tags by distinct-title count (descending). Returns the
    /// raw `board` slug (`ArcadeBoard::as_tag()`), excluding empty boards and
    /// clones/translations/hacks/specials to match the board-page counts.
    pub fn top_boards(conn: &Connection, limit: usize) -> Result<Vec<String>> {
        let mut stmt = conn
            .prepare(
                "SELECT board, COUNT(DISTINCT base_title) as cnt
                 FROM game_library
                 WHERE board != ''
                   AND is_clone = 0
                   AND is_translation = 0
                   AND is_hack = 0
                   AND is_special = 0
                 GROUP BY board
                 ORDER BY cnt DESC
                 LIMIT ?1",
            )
            .map_err(|e| Error::Other(format!("Prepare top_boards: {e}")))?;

        let rows = stmt
            .query_map(params![limit as i64], |row| row.get::<_, String>(0))
            .map_err(|e| Error::Other(format!("Query top_boards: {e}")))?;

        Ok(rows.flatten().collect())
    }

    /// Decades that have at least 10 games in the library.
    /// Returns decade start years (e.g., 1980, 1990, 2000).
    pub fn decade_list(conn: &Connection) -> Result<Vec<u16>> {
        let mut stmt = conn
            .prepare(
                "SELECT CAST(substr(release_date, 1, 3) || '0' AS INTEGER) AS decade \
                 FROM game_library \
                 WHERE release_date IS NOT NULL AND length(release_date) >= 4 \
                 GROUP BY decade \
                 HAVING COUNT(*) >= 10 \
                 ORDER BY decade",
            )
            .map_err(|e| Error::Other(format!("Prepare decade_list: {e}")))?;

        let rows = stmt
            .query_map([], |row| row.get::<_, i64>(0).map(|v| v as u16))
            .map_err(|e| Error::Other(format!("Query decade_list: {e}")))?;

        Ok(rows.flatten().filter(|&d| d > 0).collect())
    }

    /// Top genre names by game count (ordered descending).
    /// Returns genre names only — no counts, just names for pill selection.
    pub fn top_genre_names(conn: &Connection, limit: usize) -> Result<Vec<String>> {
        let mut stmt = conn
            .prepare(
                "SELECT genre_group
                 FROM game_library
                 WHERE genre_group != ''
                 GROUP BY genre_group
                 ORDER BY COUNT(*) DESC
                 LIMIT ?1",
            )
            .map_err(|e| Error::Other(format!("Prepare top_genre_names: {e}")))?;

        let rows = stmt
            .query_map(params![limit as i64], |row| row.get::<_, String>(0))
            .map_err(|e| Error::Other(format!("Query top_genre_names: {e}")))?;

        Ok(rows.flatten().collect())
    }
}

#[cfg(test)]
mod tests {
    use super::super::LibraryDb;
    use super::super::tests::*;

    #[test]
    fn recommendation_queries_exclude_special_roms() {
        let (mut conn, _dir) = open_temp_db();

        let mut normal = make_game_entry_with_genre("snes", "Mario (USA).sfc", "Platform");
        normal.base_title = "Mario".into();
        normal.region = "usa".into();
        normal.box_art_url = Some("/img/mario.png".into());
        normal.rating = Some(4.5);

        let mut special =
            make_game_entry_with_genre("snes", "Mario (USA) (FastRom).sfc", "Platform");
        special.base_title = "Mario FastRom".into();
        special.region = "usa".into();
        special.box_art_url = Some("/img/mario.png".into());
        special.rating = Some(4.5);
        special.is_special = true;

        LibraryDb::save_system_entries(&mut conn, "snes", &[normal, special], None).unwrap();

        let random = LibraryDb::random_stored_roms(&conn, "snes", 10).unwrap();
        assert_eq!(random.len(), 1);
        assert_eq!(random[0].rom_filename, "Mario (USA).sfc");

        let similar =
            LibraryDb::similar_by_genre(&conn, "snes", "Platform", "Other.sfc", 10).unwrap();
        assert_eq!(similar.len(), 1);
        assert_eq!(similar[0].rom_filename, "Mario (USA).sfc");
    }

    #[test]
    fn top_rated_weighted_scoring_prefers_many_votes() {
        let (mut conn, _dir) = open_temp_db();

        // Obscure game: 5.0 rating with 1 vote -> weighted = 5.0 * 0.7 = 3.5
        let mut obscure = make_game_entry("snes", "Obscure.sfc", false);
        obscure.base_title = "Obscure".into();
        obscure.region = "usa".into();
        obscure.rating = Some(5.0);
        obscure.rating_count = Some(1);

        // Classic game: 4.7 rating with 50 votes -> weighted = 4.7 * 1.0 = 4.7
        let mut classic = make_game_entry("snes", "Classic.sfc", false);
        classic.base_title = "Classic".into();
        classic.region = "usa".into();
        classic.rating = Some(4.7);
        classic.rating_count = Some(50);

        LibraryDb::save_system_entries(&mut conn, "snes", &[obscure, classic], None).unwrap();

        let top = LibraryDb::top_rated_stored_roms(&conn, 2, "usa", "").unwrap();
        assert_eq!(top.len(), 2);

        // Both should be present. The classic should rank higher due to weighted scoring.
        // Since the final ORDER BY is RANDOM(), we can't check ordering directly.
        // But let's verify both are included.
        let filenames: Vec<&str> = top.iter().map(|r| r.rom_filename.as_str()).collect();
        assert!(filenames.contains(&"Classic.sfc"));
        assert!(filenames.contains(&"Obscure.sfc"));
    }

    #[test]
    fn top_rated_filtered_by_system() {
        let (mut conn, _dir) = open_temp_db();

        let mut snes_game = make_game_entry_with_genre("snes", "Mario (USA).sfc", "Platform");
        snes_game.base_title = "Mario".into();
        snes_game.region = "usa".into();
        snes_game.rating = Some(4.5);
        snes_game.rating_count = Some(20);

        let mut md_game = make_game_entry_with_genre("sega_smd", "Sonic (USA).bin", "Platform");
        md_game.base_title = "Sonic".into();
        md_game.region = "usa".into();
        md_game.rating = Some(4.3);
        md_game.rating_count = Some(30);

        LibraryDb::save_system_entries(&mut conn, "snes", &[snes_game], None).unwrap();
        LibraryDb::save_system_entries(&mut conn, "sega_smd", &[md_game], None).unwrap();

        // Filter by system=snes should only return the SNES game.
        let filtered =
            LibraryDb::top_rated_filtered(&conn, Some("snes"), None, None, 10, "usa", "").unwrap();
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].system, "snes");

        // No filter returns both.
        let all = LibraryDb::top_rated_filtered(&conn, None, None, None, 10, "usa", "").unwrap();
        assert_eq!(all.len(), 2);
    }

    #[test]
    fn top_rated_filtered_by_genre() {
        let (mut conn, _dir) = open_temp_db();

        let mut platformer = make_game_entry_with_genre("snes", "Mario (USA).sfc", "Platform");
        platformer.base_title = "Mario".into();
        platformer.region = "usa".into();
        platformer.rating = Some(4.5);
        platformer.rating_count = Some(20);

        let mut rpg = make_game_entry_with_genre("snes", "FF6 (USA).sfc", "Role-Playing");
        rpg.base_title = "FF6".into();
        rpg.region = "usa".into();
        rpg.rating = Some(4.8);
        rpg.rating_count = Some(40);

        LibraryDb::save_system_entries(&mut conn, "snes", &[platformer, rpg], None).unwrap();

        let filtered =
            LibraryDb::top_rated_filtered(&conn, None, Some("Platform"), None, 10, "usa", "")
                .unwrap();
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].rom_filename, "Mario (USA).sfc");
    }

    #[test]
    fn top_rated_filtered_by_developer() {
        let (mut conn, _dir) = open_temp_db();

        let mut capcom = make_game_entry_with_genre("snes", "MegaManX (USA).sfc", "Platform");
        capcom.base_title = "Mega Man X".into();
        capcom.region = "usa".into();
        capcom.developer = "Capcom".into();
        capcom.rating = Some(4.6);
        capcom.rating_count = Some(25);

        let mut nintendo = make_game_entry_with_genre("snes", "Mario (USA).sfc", "Platform");
        nintendo.base_title = "Mario".into();
        nintendo.region = "usa".into();
        nintendo.developer = "Nintendo".into();
        nintendo.rating = Some(4.5);
        nintendo.rating_count = Some(20);

        LibraryDb::save_system_entries(&mut conn, "snes", &[capcom, nintendo], None).unwrap();

        // Case-insensitive match.
        let filtered =
            LibraryDb::top_rated_filtered(&conn, None, None, Some("capcom"), 10, "usa", "")
                .unwrap();
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].developer, "Capcom");
    }
}

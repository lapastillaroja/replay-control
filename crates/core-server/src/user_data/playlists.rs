//! Persistent, storage-local playlists. The rebuildable game index never owns membership.
use replay_control_core::playlist::{Artwork as Art, Edit, FREE_LIMIT, GameKey, Playlist};
use rusqlite::{Connection, OptionalExtension, Result, Transaction, params};
use std::collections::{HashMap, HashSet};
use uuid::Uuid;

use crate::library_db::GameEntry;

pub(super) fn init(conn: &Connection) -> Result<()> {
    conn.execute_batch("CREATE TABLE IF NOT EXISTS playlist(
      id BLOB PRIMARY KEY NOT NULL CHECK(length(id)=16), name TEXT NOT NULL, search TEXT,
      visible INTEGER NOT NULL DEFAULT 1, artwork TEXT NOT NULL DEFAULT '\"Automatic\"',
      created_at INTEGER NOT NULL DEFAULT(unixepoch()), position INTEGER NOT NULL);
      CREATE TABLE IF NOT EXISTS playlist_game(
      playlist_id BLOB NOT NULL REFERENCES playlist(id) ON DELETE CASCADE,
      system TEXT NOT NULL, rom_filename TEXT NOT NULL, display_name TEXT NOT NULL,
      crc32 INTEGER, rc_hash TEXT, position INTEGER NOT NULL, added_at INTEGER NOT NULL DEFAULT(unixepoch()),
      PRIMARY KEY(playlist_id,system,rom_filename));
      CREATE INDEX IF NOT EXISTS playlist_game_identity ON playlist_game(system,rom_filename);")
}

pub fn id(value: &str) -> Result<[u8; 16]> {
    Uuid::parse_str(value)
        .ok()
        .filter(|v| v.to_string() == value && v.get_version_num() == 7)
        .map(Uuid::into_bytes)
        .ok_or(rusqlite::Error::InvalidQuery)
}

fn row(r: &rusqlite::Row<'_>) -> Result<Playlist> {
    Ok(Playlist {
        id: Uuid::from_bytes(r.get(0)?).to_string(),
        name: r.get(1)?,
        search: r.get(2)?,
        visible: r.get(3)?,
        artwork: serde_json::from_str(&r.get::<_, String>(4)?).unwrap_or_default(),
    })
}

pub fn list(conn: &Connection) -> Result<Vec<Playlist>> {
    conn.prepare("SELECT id,name,search,visible,artwork FROM playlist ORDER BY position,id DESC")?
        .query_map([], row)?
        .collect()
}

pub fn shortcuts(conn: &Connection) -> Result<Vec<(String, String)>> {
    conn.prepare("SELECT id, name FROM playlist ORDER BY position, id DESC LIMIT 5")?
        .query_map([], |row| {
            Ok((Uuid::from_bytes(row.get(0)?).to_string(), row.get(1)?))
        })?
        .collect()
}

pub fn get(conn: &Connection, key: &str) -> Result<Playlist> {
    conn.query_row(
        "SELECT id,name,search,visible,artwork FROM playlist WHERE id=?",
        [id(key)?],
        row,
    )
}

pub fn memberships(conn: &Connection, game: &GameKey) -> Result<Vec<String>> {
    conn.prepare("SELECT playlist_id FROM playlist_game WHERE system=? AND rom_filename=?")?
        .query_map(params![game.system, game.filename], |r| {
            Ok(Uuid::from_bytes(r.get(0)?).to_string())
        })?
        .collect()
}

#[derive(Clone, Debug, PartialEq)]
pub struct Member {
    pub game: GameKey,
    pub title: String,
    pub crc: Option<u32>,
    pub hash: Option<String>,
    pub added: i64,
}
impl Member {
    pub fn matches(&self, entry: &GameEntry) -> bool {
        self.game.system == entry.system && self.compatible(entry.crc32, entry.rc_hash.as_deref())
    }

    fn compatible(&self, crc: Option<u32>, hash: Option<&str>) -> bool {
        self.crc.zip(crc).is_none_or(|(a, b)| a == b)
            && self.hash.as_deref().zip(hash).is_none_or(|(a, b)| a == b)
    }
}

fn member(r: &rusqlite::Row<'_>) -> Result<Member> {
    Ok(Member {
        game: GameKey {
            system: r.get(0)?,
            filename: r.get(1)?,
        },
        title: r.get(2)?,
        crc: r.get(3)?,
        hash: r.get(4)?,
        added: r.get(5)?,
    })
}

pub fn members(conn: &Connection, key: &str, limit: i64) -> Result<Vec<Member>> {
    conn.prepare("SELECT system,rom_filename,display_name,crc32,rc_hash,added_at FROM playlist_game WHERE playlist_id=? ORDER BY position LIMIT ?")?
        .query_map(params![id(key)?,limit],member)?.collect()
}

pub fn count(conn: &Connection, key: &str) -> Result<usize> {
    conn.query_row(
        "SELECT COUNT(*) FROM playlist_game WHERE playlist_id=?",
        [id(key)?],
        |r| r.get::<_, i64>(0).map(|n| n as usize),
    )
}

fn add(tx: &Transaction, key: [u8; 16], entry: &GameEntry) -> Result<()> {
    tx.execute("INSERT INTO playlist_game(playlist_id,system,rom_filename,display_name,crc32,rc_hash,position)
        SELECT ?1,?2,?3,?4,?5,?6,coalesce(max(position),0)+1 FROM playlist_game WHERE playlist_id=?1
        ON CONFLICT DO NOTHING",params![key,entry.system,entry.rom_filename,entry.display_name.as_ref().unwrap_or(&entry.rom_filename),entry.crc32,entry.rc_hash])?;
    Ok(())
}

fn reorder<T: PartialEq>(items: &mut Vec<T>, item: &T, position: usize) -> Result<()> {
    let at = items
        .iter()
        .position(|i| i == item)
        .ok_or(rusqlite::Error::QueryReturnedNoRows)?;
    let value = items.remove(at);
    items.insert(position.saturating_sub(1).min(items.len()), value);
    Ok(())
}

fn valid_name(name: &str) -> Result<&str> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 80 || name.chars().any(char::is_control) {
        return Err(rusqlite::Error::InvalidQuery);
    }
    Ok(name)
}

/// Creation limits and insertion share the same write transaction.
fn set_artwork(tx: &Transaction, uid: [u8; 16], artwork: &Art) -> Result<()> {
    tx.execute(
        "UPDATE playlist SET artwork=? WHERE id=?",
        params![
            serde_json::to_string(artwork).map_err(|_| rusqlite::Error::InvalidQuery)?,
            uid
        ],
    )?;
    Ok(())
}

pub fn change(
    tx: &Transaction,
    key: &str,
    edit: Edit,
    entry: Option<&GameEntry>,
    insider: bool,
) -> Result<Option<String>> {
    use Edit::*;
    let invalid = || rusqlite::Error::InvalidQuery;
    let duplicate = matches!(edit, Duplicate);
    let edit = match edit {
        NewestFirst => {
            tx.execute("UPDATE playlist SET position=0", [])?;
            return Ok(Some(String::new()));
        }
        Duplicate => {
            let original = get(tx, key)?;
            Create {
                name: format!("{} (2)", original.name.chars().take(76).collect::<String>()),
                search: original.search,
                game: None,
            }
        }
        other => other,
    };
    if let Create { name, search, game } = edit {
        if search.is_some() && game.is_some() {
            return Err(invalid());
        }
        let used: i64 = tx.query_row(
            "SELECT count(*) FROM playlist WHERE (search IS NULL)=?",
            [search.is_none()],
            |r| r.get(0),
        )?;
        if !insider && used >= FREE_LIMIT as i64 {
            return Ok(None);
        }
        let new = Uuid::now_v7();
        tx.execute("INSERT INTO playlist(id,name,search,position) SELECT ?,?,?,coalesce(min(position),0)-1 FROM playlist",
            params![new.as_bytes(),valid_name(&name)?,search])?;
        if duplicate {
            tx.execute("INSERT INTO playlist_game SELECT ?,system,rom_filename,display_name,crc32,rc_hash,position,added_at FROM playlist_game WHERE playlist_id=?",params![new.as_bytes(),id(key)?])?;
        }
        if game.is_some() {
            add(tx, new.into_bytes(), entry.ok_or_else(invalid)?)?
        }
        return Ok(Some(new.to_string()));
    }
    let playlist = get(tx, key)?;
    let uid = id(key)?;
    match edit {
        Delete => {
            tx.execute("DELETE FROM playlist_game WHERE playlist_id=?", [uid])?;
            tx.execute("DELETE FROM playlist WHERE id=?", [uid])?;
        }
        Rename(name) => {
            tx.execute(
                "UPDATE playlist SET name=? WHERE id=?",
                params![valid_name(&name)?, uid],
            )?;
        }
        Search { name, query } if playlist.search.is_some() => {
            tx.execute(
                "UPDATE playlist SET name=?,search=? WHERE id=?",
                params![valid_name(&name)?, query, uid],
            )?;
        }
        Visible(visible) => {
            tx.execute(
                "UPDATE playlist SET visible=? WHERE id=?",
                params![visible, uid],
            )?;
        }
        Artwork(art) if insider || art == Art::Automatic => set_artwork(tx, uid, &art)?,
        Move(position) => {
            let mut ids = list(tx)?.into_iter().map(|p| p.id).collect::<Vec<_>>();
            reorder(&mut ids, &key.to_string(), position)?;
            let mut stmt = tx.prepare("UPDATE playlist SET position=? WHERE id=?")?;
            for (i, value) in ids.iter().enumerate() {
                stmt.execute(params![i as i64, id(value)?])?;
            }
        }
        Add(_) if playlist.search.is_none() => add(tx, uid, entry.ok_or_else(invalid)?)?,
        Remove(game) => {
            tx.execute(
                "DELETE FROM playlist_game WHERE playlist_id=? AND system=? AND rom_filename=?",
                params![uid, game.system, game.filename],
            )?;
        }
        MoveGame(game, position) => {
            let mut games = members(tx, key, -1)?
                .into_iter()
                .map(|m| m.game)
                .collect::<Vec<_>>();
            reorder(&mut games, &game, position)?;
            let mut stmt=tx.prepare("UPDATE playlist_game SET position=? WHERE playlist_id=? AND system=? AND rom_filename=? AND position<>?1")?;
            for (i, g) in games.iter().enumerate() {
                stmt.execute(params![i as i64, uid, g.system, g.filename])?;
            }
        }
        _ => return Err(invalid()),
    }
    Ok(Some(key.to_owned()))
}

pub fn snapshots(conn: &Connection) -> Result<Vec<Member>> {
    conn.prepare(
        "SELECT DISTINCT system,rom_filename,display_name,crc32,rc_hash,0 FROM playlist_game",
    )?
    .query_map([], member)?
    .collect()
}

pub struct Repair(Member, String, Option<u32>, Option<String>);

#[derive(Clone)]
struct Identity {
    filename: String,
    crc: Option<u32>,
    hash: Option<String>,
}

impl Identity {
    fn read(row: &rusqlite::Row<'_>) -> Result<Self> {
        Ok(Self {
            filename: row.get(0)?,
            crc: row.get(1)?,
            hash: row.get(2)?,
        })
    }

    fn repair(self, member: Member) -> Option<Repair> {
        let crc = self.crc.or(member.crc);
        let hash = self.hash.or_else(|| member.hash.clone());
        if self.filename == member.game.filename && crc == member.crc && hash == member.hash {
            return None;
        }
        Some(Repair(member, self.filename, crc, hash))
    }
}

pub fn repairs(conn: &Connection, items: Vec<Member>) -> Result<Vec<Repair>> {
    let mut fixes = Vec::new();
    let mut missing = HashMap::<String, Vec<Member>>::new();
    let mut lookup = conn.prepare(
        "SELECT rom_filename,crc32,rc_hash FROM game_library WHERE system=? AND rom_filename=?",
    )?;
    for item in items {
        let exact = lookup
            .query_row(
                params![item.game.system, item.game.filename],
                Identity::read,
            )
            .optional()?;
        if let Some(found) = exact.filter(|found| item.compatible(found.crc, found.hash.as_deref()))
        {
            fixes.extend(found.repair(item));
        } else if item.crc.is_some() || item.hash.is_some() {
            missing
                .entry(item.game.system.clone())
                .or_default()
                .push(item);
        }
    }
    for (system, members) in missing {
        recover_missing(conn, &system, members, &mut fixes)?;
    }
    Ok(fixes)
}

// Scan each affected system once, retaining candidates only for missing games.
fn recover_missing(
    conn: &Connection,
    system: &str,
    members: Vec<Member>,
    fixes: &mut Vec<Repair>,
) -> Result<()> {
    let mut by_crc = HashMap::<u32, Vec<usize>>::new();
    let mut by_hash = HashMap::<&str, Vec<usize>>::new();
    for (index, member) in members.iter().enumerate() {
        if let Some(crc) = member.crc {
            by_crc.entry(crc).or_default().push(index);
        }
        if let Some(hash) = member.hash.as_deref() {
            by_hash.entry(hash).or_default().push(index);
        }
    }
    let mut candidates = HashMap::<usize, Option<Identity>>::new();
    let mut query =
        conn.prepare("SELECT rom_filename,crc32,rc_hash FROM game_library WHERE system=?")?;
    for row in query.query_map([system], Identity::read)? {
        let game = row?;
        let crc_matches = game.crc.and_then(|crc| by_crc.get(&crc));
        let hash_matches = game.hash.as_deref().and_then(|hash| by_hash.get(hash));
        for &index in crc_matches.into_iter().chain(hash_matches).flatten() {
            if !members[index].compatible(game.crc, game.hash.as_deref()) {
                continue;
            }
            candidates
                .entry(index)
                .and_modify(|candidate| {
                    if candidate
                        .as_ref()
                        .is_some_and(|old| old.filename != game.filename)
                    {
                        *candidate = None;
                    }
                })
                .or_insert_with(|| Some(game.clone()));
        }
    }
    for (index, member) in members.into_iter().enumerate() {
        if let Some(Some(found)) = candidates.remove(&index) {
            fixes.extend(found.repair(member));
        }
    }
    Ok(())
}

fn rename_pin(tx: &Transaction, playlist: Playlist, old: &GameKey, new: &str) -> Result<()> {
    if playlist.artwork.pin() == Some(old) {
        let artwork = playlist.artwork.with_pin(Some(GameKey {
            system: old.system.clone(),
            filename: new.to_owned(),
        }));
        set_artwork(tx, id(&playlist.id)?, &artwork)?;
    }
    Ok(())
}

pub(super) fn rename_game(tx: &Transaction, system: &str, old: &str, new: &str) -> Result<()> {
    let game = GameKey {
        system: system.to_owned(),
        filename: old.to_owned(),
    };
    let mut update = tx.prepare("UPDATE OR IGNORE playlist_game SET rom_filename=? WHERE system=? AND rom_filename=? RETURNING playlist_id")?;
    let moved = update
        .query_map(params![new, system, old], |row| row.get::<_, [u8; 16]>(0))?
        .collect::<Result<HashSet<_>>>()?;
    for playlist in list(tx)? {
        if playlist.search.is_some() || moved.contains(&id(&playlist.id)?) {
            rename_pin(tx, playlist, &game, new)?;
        }
    }
    Ok(())
}

pub fn apply_repairs(tx: &Transaction, fixes: Vec<Repair>) -> Result<()> {
    let mut stmt = tx.prepare(
        "UPDATE OR IGNORE playlist_game SET rom_filename=?,crc32=?,rc_hash=?
        WHERE system=? AND rom_filename=? AND crc32 IS ? AND rc_hash IS ? RETURNING playlist_id",
    )?;
    for Repair(item, name, crc, hash) in fixes {
        let ids = stmt.query_map(
            params![
                name,
                crc,
                hash,
                item.game.system,
                item.game.filename,
                item.crc,
                item.hash
            ],
            |row| row.get::<_, [u8; 16]>(0),
        )?;
        for uid in ids {
            let uid = uid?;
            if item.game.filename != name {
                rename_pin(
                    tx,
                    get(tx, &Uuid::from_bytes(uid).to_string())?,
                    &item.game,
                    &name,
                )?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{library_db::LibraryDb, user_data_db::UserDataDb};

    fn db() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        UserDataDb::init_tables(&conn).unwrap();
        conn
    }
    fn create(smart: bool) -> Edit {
        Edit::Create {
            name: "List".into(),
            search: smart.then(|| "{}".into()),
            game: None,
        }
    }
    fn game(n: usize) -> GameKey {
        GameKey {
            system: "nes".into(),
            filename: format!("{n}.nes"),
        }
    }
    fn entry(n: usize) -> GameEntry {
        GameEntry {
            system: "nes".into(),
            rom_filename: game(n).filename,
            crc32: Some(42),
            ..Default::default()
        }
    }
    #[test]
    fn independent_limits_and_no_loss_on_expiry() {
        let mut db = db();
        let tx = db.transaction().unwrap();
        for smart in [false, true] {
            for _ in 0..FREE_LIMIT {
                assert!(
                    change(&tx, "", create(smart), None, false)
                        .unwrap()
                        .is_some()
                )
            }
            assert!(
                change(&tx, "", create(smart), None, false)
                    .unwrap()
                    .is_none()
            );
            let key = change(&tx, "", create(smart), None, true).unwrap().unwrap();
            assert!(id(&key).is_ok());
            change(&tx, &key, Edit::Rename("Mine".into()), None, false).unwrap();
            assert_eq!(get(&tx, &key).unwrap().name, "Mine");
            assert!(
                change(&tx, &key, Edit::Duplicate, None, false)
                    .unwrap()
                    .is_none()
            );
        }
        assert_eq!(list(&tx).unwrap().len(), 8);
    }
    #[test]
    fn shortcuts_follow_manager_order_even_when_hidden_on_home() {
        let mut db = db();
        let tx = db.transaction().unwrap();
        let mut ids = Vec::new();
        for i in 0..6 {
            ids.push(
                change(&tx, "", create(i % 2 == 0), None, false)
                    .unwrap()
                    .unwrap(),
            );
        }
        let first = &ids[0];
        change(&tx, first, Edit::Move(1), None, false).unwrap();
        change(&tx, first, Edit::Visible(false), None, false).unwrap();
        change(&tx, first, Edit::Rename("Trip".into()), None, false).unwrap();
        let links = shortcuts(&tx).unwrap();
        assert_eq!(links.len(), 5);
        assert_eq!(links[0], (first.clone(), "Trip".into()));
        assert_eq!(links[1].0, ids[5]);
    }

    #[test]
    fn ordering_duplicate_add_rename_delete() {
        let mut db = db();
        let tx = db.transaction().unwrap();
        let key = change(&tx, "", create(false), None, false)
            .unwrap()
            .unwrap();
        for i in (1..=101).chain([95]) {
            change(&tx, &key, Edit::Add(game(i)), Some(&entry(i)), false).unwrap();
        }
        change(&tx, &key, Edit::MoveGame(game(95), 3), None, false).unwrap();
        let rows = members(&tx, &key, -1).unwrap();
        assert_eq!(rows.len(), 101);
        assert_eq!(rows[2].game, game(95));
        let smart = change(&tx, "", create(true), None, false).unwrap().unwrap();
        for playlist in [&key, &smart] {
            set_artwork(&tx, id(playlist).unwrap(), &Art::Featured(Some(game(95)))).unwrap();
        }
        UserDataDb::rename_for_rom(&tx, "nes", "95.nes", "New.nes").unwrap();
        for playlist in [&key, &smart] {
            assert_eq!(
                get(&tx, playlist).unwrap().artwork,
                Art::Featured(Some(GameKey {
                    system: "nes".into(),
                    filename: "New.nes".into()
                }))
            );
        }
        assert_eq!(members(&tx, &key, 3).unwrap()[2].game.filename, "New.nes");
        UserDataDb::delete_for_rom(&tx, "nes", "New.nes");
        assert_eq!(count(&tx, &key).unwrap(), 100);
    }
    #[test]
    fn exact_matches_win_and_two_matching_hashes_count_as_one_candidate() {
        let mut db = db();
        let tx = db.transaction().unwrap();
        let key = change(&tx, "", create(false), None, false)
            .unwrap()
            .unwrap();
        let mut old = entry(1);
        old.rc_hash = Some("same".into());
        add(&tx, id(&key).unwrap(), &old).unwrap();
        let mut renamed = entry(2);
        renamed.rc_hash = old.rc_hash.clone();
        let mut index = Connection::open_in_memory().unwrap();
        LibraryDb::init_tables(&index).unwrap();
        LibraryDb::save_system_entries(&mut index, "nes", &[old, renamed.clone()], None).unwrap();
        assert!(repairs(&index, snapshots(&tx).unwrap()).unwrap().is_empty());
        LibraryDb::save_system_entries(&mut index, "nes", &[renamed], None).unwrap();
        let fixes = repairs(&index, snapshots(&tx).unwrap()).unwrap();
        assert_eq!(fixes.len(), 1);
        apply_repairs(&tx, fixes).unwrap();
        assert_eq!(members(&tx, &key, -1).unwrap()[0].game, game(2));
    }

    #[test]
    fn recover_only_unique_non_conflicting_matches() {
        let mut db = db();
        let tx = db.transaction().unwrap();
        let key = change(&tx, "", create(false), None, false)
            .unwrap()
            .unwrap();
        let mut old = entry(1);
        old.rc_hash = Some("hash".into());
        add(&tx, id(&key).unwrap(), &old).unwrap();
        set_artwork(&tx, id(&key).unwrap(), &Art::Panorama(Some(game(1)))).unwrap();
        let mut index = Connection::open_in_memory().unwrap();
        LibraryDb::init_tables(&index).unwrap();
        let mut conflict = entry(3);
        conflict.rc_hash = Some("other".into());
        for games in [
            vec![],
            vec![conflict],
            vec![entry(2), entry(3)],
            vec![entry(2)],
        ] {
            LibraryDb::save_system_entries(&mut index, "nes", &games, None).unwrap();
            let fixes = repairs(&index, snapshots(&tx).unwrap()).unwrap();
            let expected = games.len() == 1 && games[0].rom_filename == "2.nes";
            assert_eq!(fixes.len(), usize::from(expected));
            apply_repairs(&tx, fixes).unwrap();
        }
        assert_eq!(members(&tx, &key, -1).unwrap()[0].game, game(2));
        assert_eq!(
            get(&tx, &key).unwrap().artwork,
            Art::Panorama(Some(game(2)))
        );
    }
}

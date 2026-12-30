//! Measure series resolution separately from scan I/O and database writes.
use replay_control_core_server::{
    alias_matching::build_wikidata_series_tuples, init_catalog, library_db::LibraryDb,
};
use rusqlite::{Connection, OpenFlags};
use std::{env, error::Error, time::Instant};

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<_> = env::args().skip(1).collect();
    let [catalog, library] = args.as_slice() else {
        return Err("usage: series_bench catalog.sqlite library.db".into());
    };
    init_catalog(catalog).await?;
    let db = Connection::open_with_flags(library, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    db.execute_batch("BEGIN")?;
    let systems = LibraryDb::active_systems(&db)?;
    println!("run,system,roms,memberships,micros");
    for run in 0..4 {
        for system in &systems {
            let games = LibraryDb::load_system_entries(&db, system)?;
            let start = Instant::now();
            let matches = build_wikidata_series_tuples(system, &games).await?;
            let elapsed = start.elapsed().as_micros();
            println!("{run},{system},{},{},{elapsed}", games.len(), matches.len());
        }
    }
    Ok(())
}

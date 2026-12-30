//! Async SQLite connection pool built on deadpool.
//!
//! Two pools per DB (read N, write 1), filesystem-aware journal-mode
//! selection (WAL on POSIX, DELETE on exFAT/NFS), corruption flag, internal
//! write gate that auto-activates on DELETE-mode pools.
//!
//! Safety contract:
//! - WAL recovery runs once per `DbPool` instance before any deadpool
//!   connection exists. Per-connection opens never touch sidecar files.
//! - Destructive ops (`reset_to_empty`, `replace_with_file`, `reopen` to a
//!   new path) drain in-flight connections before mutating files; abort if
//!   drain times out so a stuck closure can't race the unlink.
//! - `try_read` / `try_write` return typed `DbError`. Cascade gates that
//!   treat unavailability as "no rows" produce silent data loss; see
//!   `investigations/2026-05-01-library-wal-unlink-under-live-connections.md`.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use deadpool::Runtime;
use deadpool::managed::{self, Metrics, RecycleError};
use deadpool_sync::SyncWrapper;
use thiserror::Error;
use tokio::sync::{OwnedRwLockReadGuard, OwnedRwLockWriteGuard, RwLock};
use tokio::time::timeout as with_timeout;

pub use rusqlite;

use crate::sqlite::{self, JournalMode};
use replay_control_core::error::Error as CoreError;

/// Each connection uses the journal mode chosen by the pool's warmup.
struct SqliteManager {
    db_path: PathBuf,
    label: String,
    /// Actual journal mode determined at pool creation by querying the DB.
    journal_mode: JournalMode,
    /// Whether this manager creates write-pool connections. Read connections
    /// set `query_only = ON` for safety.
    is_write: bool,
    /// Read cache size in KiB. Applied as `PRAGMA cache_size = -N`.
    read_cache_kib: i64,
    /// Write cache size in KiB. Applied as `PRAGMA cache_size = -N`.
    write_cache_kib: i64,
    /// Throttle `PRAGMA optimize` to at most once per hour.
    last_optimize: Arc<std::sync::Mutex<std::time::Instant>>,
}

impl std::fmt::Debug for SqliteManager {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SqliteManager")
            .field("db_path", &self.db_path)
            .field("journal_mode", &self.journal_mode)
            .field("label", &self.label)
            .field("is_write", &self.is_write)
            .field("read_cache_kib", &self.read_cache_kib)
            .field("write_cache_kib", &self.write_cache_kib)
            .finish()
    }
}

async fn create_managed_connection(
    db_path: PathBuf,
    label: String,
    journal_mode: JournalMode,
    is_write: bool,
    read_cache_kib: i64,
    write_cache_kib: i64,
) -> Result<SyncWrapper<rusqlite::Connection>, rusqlite::Error> {
    SyncWrapper::new(Runtime::Tokio1, move || {
        let conn = journal_mode.open(&db_path, &label).map_err(|e| {
            rusqlite::Error::SqliteFailure(rusqlite::ffi::Error::new(1), Some(e.to_string()))
        })?;

        // Per-role PRAGMAs (on top of the base PRAGMAs from open_connection):
        // Cache sizes are configured in KiB so the measurement harness can
        // compare 2 MB vs 4 MB variants directly.
        if is_write {
            conn.execute_batch(&format!("PRAGMA cache_size = -{};", write_cache_kib))?;
        } else {
            conn.execute_batch(&format!("PRAGMA cache_size = -{};", read_cache_kib))?;
        }
        if !is_write {
            // Read connections should never modify data (defense-in-depth).
            conn.execute_batch("PRAGMA query_only = ON;")?;
        }

        Ok(conn)
    })
    .await
}

impl managed::Manager for SqliteManager {
    type Type = SyncWrapper<rusqlite::Connection>;
    type Error = rusqlite::Error;

    async fn create(&self) -> Result<SyncWrapper<rusqlite::Connection>, Self::Error> {
        let db_path = self.db_path.clone();
        let is_write = self.is_write;
        let label = self.label.clone();
        let read_cache_kib = self.read_cache_kib;
        let write_cache_kib = self.write_cache_kib;
        create_managed_connection(
            db_path,
            label,
            self.journal_mode,
            is_write,
            read_cache_kib,
            write_cache_kib,
        )
        .await
    }

    async fn recycle(
        &self,
        conn: &mut SyncWrapper<rusqlite::Connection>,
        _metrics: &Metrics,
    ) -> managed::RecycleResult<Self::Error> {
        // Skip the SELECT health check (Matrix SDK found this 3.5x faster).
        // If the connection is broken, interact() will fail and the pool
        // will discard it automatically.
        if conn.is_mutex_poisoned() {
            return Err(RecycleError::message("mutex poisoned"));
        }

        // Run PRAGMA optimize at most once per hour on write connections to
        // keep query planner statistics fresh without adding overhead to every
        // pool return. Read connections are query_only and cannot run it.
        let should_optimize = self.is_write
            && self
                .last_optimize
                .lock()
                .ok()
                .is_some_and(|last| last.elapsed() > std::time::Duration::from_secs(3600));

        if should_optimize {
            let result = conn
                .interact(|conn| {
                    conn.execute_batch("PRAGMA analysis_limit = 400; PRAGMA optimize;")
                })
                .await;
            match result {
                Ok(Ok(())) => {
                    if let Ok(mut last) = self.last_optimize.lock() {
                        *last = std::time::Instant::now();
                    }
                }
                Ok(Err(e)) => {
                    tracing::debug!("PRAGMA optimize failed: {e}");
                }
                Err(e) => {
                    tracing::debug!("PRAGMA optimize interact failed: {e}");
                }
            }
        }

        Ok(())
    }
}

/// Alias for a deadpool pool using our custom manager.
type SqlitePool = managed::Pool<SqliteManager>;

/// Read vs. write — drives gate handling and metric routing in
/// [`DbPool::dispatch`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Op {
    Read,
    Write,
}

impl Op {
    fn kind(self) -> &'static str {
        match self {
            Op::Read => "read",
            Op::Write => "write",
        }
    }
}

/// Why a `try_read`/`try_write` could not complete. `Closed`/`Corrupt`/`Busy`
/// are pool-state signals (treat as "skip", never as "no rows"); `Sql`,
/// `Acquire`, `Interact` carry the underlying typed error so callers can
/// match (e.g. on `rusqlite::ErrorCode::DatabaseBusy`).
#[derive(Debug, Error)]
pub enum DbError {
    #[error("DB pool is closed")]
    Closed,
    #[error("DB pool is corrupt — awaiting recovery")]
    Corrupt,
    #[error("DB is busy (write in flight)")]
    Busy,
    #[error("DB operation timed out after {0:?}")]
    Timeout(std::time::Duration),
    #[error("connection acquire failed: {0}")]
    Acquire(#[from] deadpool::managed::PoolError<rusqlite::Error>),
    #[error("interact dispatch failed: {0}")]
    Interact(#[from] deadpool_sync::InteractError),
    #[error("SQL: {0}")]
    Sql(#[from] rusqlite::Error),
    #[error("{0}")]
    Other(String),
}

/// Connection pool for a single SQLite database.
///
/// Uses `deadpool` for true concurrent reads (WAL mode allows multiple readers)
/// with separate read and write pools.
///
/// - **Read pool**: `max_size=3` (both WAL and DELETE modes support concurrent readers)
/// - **Write pool**: `max_size=1` (SQLite serialises writes)
///
/// Provides async `read()` / `try_read()` / `try_write()` helpers that use
/// deadpool's native async API: `pool.get().await` for connection acquisition
/// and `conn.interact()` for running closures on a blocking thread. This
/// ensures waiting for a connection never pins a tokio worker thread.
///
/// The pools are wrapped in `Arc<RwLock<>>` so that `close()` / `reopen()` can
/// swap them across all clones of the same `DbPool`.
type CorruptionCallback = Arc<std::sync::RwLock<Option<Box<dyn Fn() + Send + Sync>>>>;

#[derive(Clone)]
pub struct DbPool {
    /// Multiple readers can run alongside enrichment and image indexing on WAL.
    read_pool: Arc<std::sync::RwLock<Option<SqlitePool>>>,
    /// Single write connection (SQLite serialises writes).
    write_pool: Arc<std::sync::RwLock<Option<SqlitePool>>>,
    db_path: Arc<std::sync::RwLock<PathBuf>>,
    label: &'static str,
    /// Read-pool size, captured for `reopen()`.
    read_size: usize,
    /// Read cache size in KiB, captured for `reopen()`.
    read_cache_kib: i64,
    /// Write cache size in KiB, captured for `reopen()`.
    write_cache_kib: i64,
    /// Opener function for creating additional connections (used by `reopen()`
    /// to verify the DB is accessible before rebuilding pools).
    opener: fn(&Path) -> replay_control_core::error::Result<rusqlite::Connection>,
    /// Set when a query returns SQLITE_CORRUPT (11) or SQLITE_NOTADB (26).
    /// Once set, the pool is closed and all reads/writes return None until
    /// the DB is rebuilt/repaired and the flag is cleared. NOTADB covers the
    /// case where the file's 16-byte magic header has been overwritten and
    /// SQLite refuses to identify it as a database at all.
    corrupt: Arc<AtomicBool>,
    /// True once recovery has run for `db_path`. Reopen to a different
    /// path or to a freshly-unlinked file resets to false.
    recovered: Arc<AtomicBool>,
    /// Shared across both pools and retained across close/reopen.
    journal_gate: Arc<RwLock<()>>,
    /// Fires on every actual transition of the corruption flag — both
    /// false→true (`mark_corrupt`) and true→false (`reopen` success path).
    /// Lets the host crate broadcast a status event without each call site
    /// needing to remember to do so. Idempotent flag writes do not re-fire.
    on_corruption_change: CorruptionCallback,
    /// Lifetime counters per pool. Cheap (atomic adds) and surfaced via
    /// `metrics()` for the next "is the DB pool starved?" investigation.
    /// See Tier 5 of `2026-04-29-pool-design-findings.md`.
    metrics: Arc<PoolMetrics>,
}

#[derive(Debug, Default)]
pub struct PoolMetrics {
    pub reads_started: AtomicU64,
    pub reads_completed: AtomicU64,
    pub reads_returned_none: AtomicU64,
    pub reads_timed_out: AtomicU64,
    pub writes_started: AtomicU64,
    pub writes_completed: AtomicU64,
    pub writes_timed_out: AtomicU64,
    pub gate_blocked_reads: AtomicU64,
}

#[derive(Debug, Clone, Copy, Default, serde::Serialize, serde::Deserialize)]
pub struct PoolMetricsSnapshot {
    pub reads_started: u64,
    pub reads_completed: u64,
    pub reads_returned_none: u64,
    pub reads_timed_out: u64,
    pub writes_started: u64,
    pub writes_completed: u64,
    pub writes_timed_out: u64,
    pub gate_blocked_reads: u64,
}

impl PoolMetrics {
    fn snapshot(&self) -> PoolMetricsSnapshot {
        PoolMetricsSnapshot {
            reads_started: self.reads_started.load(Ordering::Relaxed),
            reads_completed: self.reads_completed.load(Ordering::Relaxed),
            reads_returned_none: self.reads_returned_none.load(Ordering::Relaxed),
            reads_timed_out: self.reads_timed_out.load(Ordering::Relaxed),
            writes_started: self.writes_started.load(Ordering::Relaxed),
            writes_completed: self.writes_completed.load(Ordering::Relaxed),
            writes_timed_out: self.writes_timed_out.load(Ordering::Relaxed),
            gate_blocked_reads: self.gate_blocked_reads.load(Ordering::Relaxed),
        }
    }
}

/// A timeout stops the caller waiting. The blocking operation retains its checkout
/// and journal guard until SQLite finishes.
const INTERACT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(15);
const SLOW_OP_LOG_THRESHOLD: std::time::Duration = std::time::Duration::from_millis(500);

const ACQUIRE_TIMEOUT: Duration = Duration::from_secs(10);

// An owned guard travels with the blocking operation, even if its caller goes away.
enum JournalGuard {
    Read { _guard: OwnedRwLockReadGuard<()> },
    Write { _guard: OwnedRwLockWriteGuard<()> },
}

/// Close `pool` and wait for in-flight `Object`s to drop. Returns `true`
/// on a clean drain, `false` on timeout — destructive callers
/// (`with_fresh_file`) abort on `false` so a stuck `interact()` closure
/// doesn't race a follow-up `delete_db_files`.
async fn drain_pool(pool: SqlitePool, kind: &'static str, label: &'static str) -> bool {
    pool.close();
    let deadline = std::time::Instant::now() + INTERACT_TIMEOUT * 2;
    while pool.status().size > 0 && std::time::Instant::now() < deadline {
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    let remaining = pool.status().size;
    if remaining > 0 {
        tracing::warn!(
            "{label}: {kind} pool drain timed out — {remaining} connection(s) still outstanding"
        );
        return false;
    }
    true
}

/// Build a deadpool `SqlitePool` with the given size.
fn build_pool(
    db_path: &Path,
    journal_mode: JournalMode,
    is_write: bool,
    label: &str,
    max_size: usize,
    read_cache_kib: i64,
    write_cache_kib: i64,
) -> Result<SqlitePool, Box<dyn std::error::Error>> {
    let mgr = SqliteManager {
        db_path: db_path.to_path_buf(),
        label: label.to_string(),
        journal_mode,
        is_write,
        read_cache_kib,
        write_cache_kib,
        last_optimize: Arc::new(std::sync::Mutex::new(std::time::Instant::now())),
    };
    let pool = managed::Pool::builder(mgr)
        .max_size(max_size)
        .wait_timeout(Some(ACQUIRE_TIMEOUT))
        .runtime(Runtime::Tokio1)
        .build()
        .map_err(|e| format!("{label}: failed to build pool: {e}"))?;
    Ok(pool)
}

/// Query the actual journal mode from an open connection.
fn query_journal_mode(conn: &rusqlite::Connection) -> JournalMode {
    conn.query_row("PRAGMA journal_mode", [], |row| row.get::<_, String>(0))
        .map(|m| {
            if m == "wal" {
                JournalMode::Wal
            } else {
                JournalMode::Delete
            }
        })
        .unwrap_or(JournalMode::Delete)
}

impl DbPool {
    /// Create a new pool. Opens the DB synchronously to detect journal mode and
    /// fail fast on inaccessible files. Deadpool connections are created lazily
    /// on first use — `Manager::create` only adds trivial role PRAGMAs
    /// (`cache_size`, `query_only`) on top of the open path we just exercised,
    /// so eagerly warming them adds no error coverage.
    /// Avoiding `block_in_place + block_on` here keeps `DbPool::new` callable
    /// from any tokio runtime flavor (including `current_thread`), which lets
    /// integration tests run without the multi-thread runtime requirement.
    pub fn new(
        db_path: PathBuf,
        label: &'static str,
        opener: fn(&Path) -> replay_control_core::error::Result<rusqlite::Connection>,
        read_size: usize,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        Self::new_with_cache(db_path, label, opener, read_size, 4096, 2048)
    }

    /// Create a new pool with explicit cache sizes in KiB.
    pub fn new_with_cache(
        db_path: PathBuf,
        label: &'static str,
        opener: fn(&Path) -> replay_control_core::error::Result<rusqlite::Connection>,
        read_size: usize,
        read_cache_kib: i64,
        write_cache_kib: i64,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        // Recovery before any connection exists — sibling deadpool opens
        // skip it (per-connection recovery would unlink WAL under live fds).
        sqlite::recover_after_unclean_shutdown(&db_path);

        let warmup = sqlite::open_connection(&db_path, label)
            .map_err(|e| format!("{label}: failed to open warmup connection: {e}"))?;
        let journal_mode = query_journal_mode(&warmup);
        drop(warmup);
        let pool = Self::new_deferred(label, opener, read_size, read_cache_kib, write_cache_kib);
        pool.install_pools(&db_path, journal_mode)?;
        Ok(pool)
    }

    fn install_pools(
        &self,
        path: &Path,
        journal_mode: JournalMode,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let label = self.label;

        let read_pool = build_pool(
            path,
            journal_mode,
            false,
            &format!("{label}_read"),
            self.read_size,
            self.read_cache_kib,
            self.write_cache_kib,
        )?;
        let write_pool = build_pool(
            path,
            journal_mode,
            true,
            &format!("{label}_write"),
            1,
            self.read_cache_kib,
            self.write_cache_kib,
        )?;

        *self.db_path.write().expect("db_path lock poisoned") = path.to_owned();
        self.recovered.store(true, Ordering::Release);
        *self.read_pool.write().expect("read pool lock poisoned") = Some(read_pool);
        *self.write_pool.write().expect("write pool lock poisoned") = Some(write_pool);
        Ok(())
    }

    /// Create a closed (empty) pool. All reads/writes return `None`
    /// (and `try_*` variants return `Err(DbError::Closed)`).
    /// Used at startup when storage is unavailable, and in tests.
    pub fn new_closed(label: &'static str) -> Self {
        Self::new_deferred(
            label,
            |_| Err(CoreError::Other("closed".into())),
            1,
            4096,
            2048,
        )
    }

    /// Create a deferred pool. Like `new_closed`, it starts with no live
    /// connections, but it keeps the real opener/config so `reopen()` can
    /// activate it once a storage path becomes available.
    pub fn new_deferred(
        label: &'static str,
        opener: fn(&Path) -> replay_control_core::error::Result<rusqlite::Connection>,
        read_size: usize,
        read_cache_kib: i64,
        write_cache_kib: i64,
    ) -> Self {
        Self {
            read_pool: Arc::new(std::sync::RwLock::new(None)),
            write_pool: Arc::new(std::sync::RwLock::new(None)),
            db_path: Arc::new(std::sync::RwLock::new(PathBuf::new())),
            label,
            read_size,
            read_cache_kib,
            write_cache_kib,
            opener,
            corrupt: Arc::new(AtomicBool::new(false)),
            recovered: Arc::new(AtomicBool::new(false)),
            journal_gate: Arc::default(),
            on_corruption_change: Arc::new(std::sync::RwLock::new(None)),
            metrics: Arc::new(PoolMetrics::default()),
        }
    }

    /// Create a pool that starts in the corrupt state — no live connections,
    /// `is_corrupt()` returns true. Differs from `new_closed` in that the DB
    /// path and the real opener are wired, so `reopen()` (called by recovery
    /// flows like Restore/Reset) can rebuild the pool against the file once
    /// it has been replaced or recreated.
    pub fn new_corrupt(
        db_path: PathBuf,
        label: &'static str,
        opener: fn(&Path) -> replay_control_core::error::Result<rusqlite::Connection>,
        read_size: usize,
    ) -> Self {
        let pool = Self::new_deferred(label, opener, read_size, 4096, 2048);
        *pool.db_path.write().expect("db_path lock poisoned") = db_path;
        pool.corrupt.store(true, Ordering::Release);
        pool
    }

    /// Snapshot the lifetime counters. Cheap atomic loads — fine to call
    /// from a debug HTTP endpoint or test.
    pub fn metrics(&self) -> PoolMetricsSnapshot {
        self.metrics.snapshot()
    }

    /// Run a read-only closure. `None` = pool unavailable; **don't read it
    /// as "no rows"**. Use [`Self::try_read`] when the result gates
    /// destructive work and the caller must distinguish unavailable from
    /// genuinely empty.
    #[track_caller]
    pub fn read<F, R>(&self, f: F) -> impl std::future::Future<Output = Option<R>> + '_
    where
        F: FnOnce(&rusqlite::Connection) -> R + Send + 'static,
        R: Send + 'static,
    {
        let caller = std::panic::Location::caller();
        async move { self.try_read_with_caller(f, caller).await.ok() }
    }

    #[track_caller]
    pub fn try_read<F, R>(&self, f: F) -> impl std::future::Future<Output = Result<R, DbError>> + '_
    where
        F: FnOnce(&rusqlite::Connection) -> R + Send + 'static,
        R: Send + 'static,
    {
        let caller = std::panic::Location::caller();
        async move { self.try_read_with_caller(f, caller).await }
    }

    async fn try_read_with_caller<F, R>(
        &self,
        f: F,
        caller: &'static std::panic::Location<'static>,
    ) -> Result<R, DbError>
    where
        F: FnOnce(&rusqlite::Connection) -> R + Send + 'static,
        R: Send + 'static,
    {
        self.metrics.reads_started.fetch_add(1, Ordering::Relaxed);
        // `dispatch` is single-typed over `&mut Connection`; reads borrow
        // immutably via reborrow. `query_only=ON` is set on read connections
        // (see `SqliteManager::create`) so a misbehaving closure can't write.
        let result = self
            .dispatch(Op::Read, &self.read_pool, INTERACT_TIMEOUT, caller, |c| {
                f(c)
            })
            .await;
        match &result {
            Ok(_) => {
                self.metrics.reads_completed.fetch_add(1, Ordering::Relaxed);
            }
            Err(e) => {
                if matches!(e, DbError::Busy) {
                    self.metrics
                        .gate_blocked_reads
                        .fetch_add(1, Ordering::Relaxed);
                }
                self.metrics
                    .reads_returned_none
                    .fetch_add(1, Ordering::Relaxed);
            }
        };
        result
    }

    /// Run a mutable closure. On DELETE-mode pools the write gate
    /// auto-activates around this call; concurrent reads get
    /// `Err(DbError::Busy)`. On WAL pools the gate stays unset.
    #[track_caller]
    pub fn try_write<F, R>(
        &self,
        f: F,
    ) -> impl std::future::Future<Output = Result<R, DbError>> + '_
    where
        F: FnOnce(&mut rusqlite::Connection) -> R + Send + 'static,
        R: Send + 'static,
    {
        let caller = std::panic::Location::caller();
        async move {
            self.try_write_with_timeout_and_caller(INTERACT_TIMEOUT, f, caller)
                .await
        }
    }

    /// Run a write closure with a caller-selected wall-clock cap.
    ///
    /// Use this for known long maintenance writes (for example bulk metadata
    /// imports). The default [`Self::try_write`] timeout remains intentionally
    /// short so UI/server-function writes still surface stuck closures quickly.
    #[track_caller]
    pub fn try_write_with_timeout<F, R>(
        &self,
        timeout: std::time::Duration,
        f: F,
    ) -> impl std::future::Future<Output = Result<R, DbError>> + '_
    where
        F: FnOnce(&mut rusqlite::Connection) -> R + Send + 'static,
        R: Send + 'static,
    {
        let caller = std::panic::Location::caller();
        async move {
            self.try_write_with_timeout_and_caller(timeout, f, caller)
                .await
        }
    }

    async fn try_write_with_timeout_and_caller<F, R>(
        &self,
        timeout: std::time::Duration,
        f: F,
        caller: &'static std::panic::Location<'static>,
    ) -> Result<R, DbError>
    where
        F: FnOnce(&mut rusqlite::Connection) -> R + Send + 'static,
        R: Send + 'static,
    {
        self.metrics.writes_started.fetch_add(1, Ordering::Relaxed);
        let result = self
            .dispatch(Op::Write, &self.write_pool, timeout, caller, f)
            .await;
        if result.is_ok() {
            self.metrics
                .writes_completed
                .fetch_add(1, Ordering::Relaxed);
        }
        result
    }

    /// Checkout and run one blocking operation, preserving ownership across cancellation.
    async fn dispatch<F, R>(
        &self,
        op: Op,
        slot: &Arc<std::sync::RwLock<Option<SqlitePool>>>,
        timeout: std::time::Duration,
        caller: &'static std::panic::Location<'static>,
        f: F,
    ) -> Result<R, DbError>
    where
        F: FnOnce(&mut rusqlite::Connection) -> R + Send + 'static,
        R: Send + 'static,
    {
        let started = std::time::Instant::now();
        let label = self.label;
        let kind = op.kind();
        if self.corrupt.load(Ordering::Acquire) {
            tracing::debug!("{label}: {kind} short-circuited: corrupt flag set");
            return Err(DbError::Corrupt);
        }
        let pool = match slot.read() {
            Ok(g) => match g.as_ref() {
                Some(p) => p.clone(),
                None => {
                    tracing::debug!("{label}: {kind} short-circuited: pool slot empty (closed)");
                    return Err(DbError::Closed);
                }
            },
            Err(_) => {
                tracing::error!("{label}: pool slot RwLock poisoned");
                return Err(DbError::Other("pool slot lock poisoned".into()));
            }
        };
        let (conn, guard) = if pool.manager().journal_mode == JournalMode::Delete {
            let gate = self.journal_gate.clone();
            let guard = match op {
                Op::Read => JournalGuard::Read {
                    _guard: gate.try_read_owned().map_err(|_| DbError::Busy)?,
                },
                Op::Write => JournalGuard::Write {
                    _guard: with_timeout(ACQUIRE_TIMEOUT, gate.write_owned())
                        .await
                        .map_err(|_| managed::PoolError::Timeout(managed::TimeoutType::Wait))?,
                },
            };
            // Checkout may open SQLite or run PRAGMA optimize on a blocking thread.
            // Cancellation must let checkout finish without starting the user's query.
            let (conn, guard) = tokio::spawn(async move { (pool.get().await, guard) })
                .await
                .map_err(|e| DbError::Other(e.to_string()))?;
            (conn?, Some(guard))
        } else {
            (pool.get().await?, None)
        };
        let pool_for_corrupt = self.clone();
        let conn = Arc::new(conn);
        let checkout = conn.clone();
        let interact = conn.interact(move |c| {
            // Keep the checkout visible to close() until SQLite has actually finished.
            let _guard = guard;
            let _checkout = checkout;
            let r = f(c);
            check_for_corruption(c, &pool_for_corrupt);
            r
        });
        match tokio::time::timeout(timeout, interact).await {
            Ok(Ok(value)) => {
                log_slow_op(label, kind, started.elapsed(), timeout, caller);
                Ok(value)
            }
            Ok(Err(e)) => {
                tracing::warn!("{label}: {kind} interact failed: {e}");
                Err(DbError::Interact(e))
            }
            Err(_) => {
                tracing::error!(
                    caller = %format_caller(caller),
                    "{label}: {kind} exceeded {:?}; closure still running on blocking pool",
                    timeout,
                );
                let counter = if op == Op::Read {
                    &self.metrics.reads_timed_out
                } else {
                    &self.metrics.writes_timed_out
                };
                counter.fetch_add(1, Ordering::Relaxed);
                Err(DbError::Timeout(timeout))
            }
        }
    }

    /// Close pools and drain in-flight `Object`s. Returns `true` on clean
    /// drain, `false` on timeout (in which case destructive followups
    /// must NOT unlink files — a stuck closure may still write to them).
    pub async fn close(&self) -> bool {
        let read = self.read_pool.write().ok().and_then(|mut g| g.take());
        let write = self.write_pool.write().ok().and_then(|mut g| g.take());
        let read_ok = match read {
            Some(p) => drain_pool(p, "read", self.label).await,
            None => true,
        };
        let write_ok = match write {
            Some(p) => drain_pool(p, "write", self.label).await,
            None => true,
        };
        // A previous close may have timed out with both pool slots already empty.
        read_ok
            && write_ok
            && with_timeout(INTERACT_TIMEOUT * 2, self.journal_gate.write())
                .await
                .is_ok()
    }

    pub async fn attach_corrupt(&self, path: &Path) -> bool {
        if !self.close().await {
            return false;
        }
        *self.db_path.write().expect("db_path lock poisoned") = path.to_owned();
        self.recovered.store(false, Ordering::Release);
        self.mark_corrupt();
        true
    }

    /// Reopen at a new DB *file* path. Drains current connections, runs
    /// WAL recovery (skipped when same path and already recovered),
    /// rebuilds both pools. Returns `false` if any step fails — pool
    /// stays closed.
    ///
    /// `db_path` is the actual SQLite file (not a storage root). All
    /// configured openers must take a file path, return a `Connection`,
    /// and not perform any path resolution of their own — that
    /// responsibility now lives at the call site, where it's typed.
    pub async fn reopen(&self, db_path: &Path) -> bool {
        let path = db_path.to_path_buf();
        if !self.close().await {
            return false;
        }

        let same_path = self.db_path.read().map(|p| *p == path).unwrap_or(false);
        if !same_path || !self.recovered.load(Ordering::Acquire) {
            sqlite::recover_after_unclean_shutdown(&path);
            self.recovered.store(true, Ordering::Release);
        }

        let journal_mode = match (self.opener)(&path) {
            Ok(c) => query_journal_mode(&c),
            Err(e) => {
                tracing::debug!("Could not warm-open {} DB: {e}", self.label);
                return false;
            }
        };

        if let Err(e) = self.install_pools(&path, journal_mode) {
            tracing::warn!("Could not rebuild {} pools: {e}", self.label);
            return false;
        }
        let was_corrupt = self.corrupt.swap(false, Ordering::AcqRel);
        if was_corrupt {
            self.fire_corruption_callback();
        }
        true
    }

    /// Drain → unlink → reopen empty. The supported "clear and rebuild"
    /// entry point.
    pub async fn reset_to_empty(&self) -> bool {
        self.with_fresh_file(|_| Ok(())).await
    }

    /// Drain → unlink → copy `src` over → reopen. Used by user-data
    /// restore-from-backup. If the restored file is corrupt the inner
    /// `reopen()` returns `false` and callers fall back to
    /// `reset_to_empty()`.
    pub async fn replace_with_file(&self, src: &Path) -> bool {
        let src = src.to_path_buf();
        self.with_fresh_file(move |dst| std::fs::copy(&src, dst).map(|_| ()))
            .await
    }

    /// Drain (abort on timeout — stuck closures must not race the
    /// unlink), unlink sidecars, populate via `mutate`, reopen.
    async fn with_fresh_file<F>(&self, mutate: F) -> bool
    where
        F: FnOnce(&Path) -> std::io::Result<()> + Send + 'static,
    {
        let path = self.db_path();
        if path.as_os_str().is_empty() {
            return false;
        }
        if !self.close().await {
            tracing::error!(
                "{}: aborting destructive op — pool drain timed out, refusing to unlink",
                self.label
            );
            return false;
        }
        sqlite::delete_db_files(&path);
        if let Err(e) = mutate(&path) {
            tracing::warn!("{}: with_fresh_file mutate failed: {e}", self.label);
            return false;
        }
        self.recovered.store(false, Ordering::Release);
        self.reopen(&path).await
    }

    /// Check if the DB has been flagged as corrupt.
    pub fn is_corrupt(&self) -> bool {
        self.corrupt.load(Ordering::Relaxed)
    }

    /// Flag corrupt. Subsequent `try_*` return `Err(DbError::Corrupt)`;
    /// pool slots stay populated (mark_corrupt is sync, called from
    /// inside `interact()`). Idempotent. Recovery is the host crate's
    /// callback: `reset_to_empty()` or `replace_with_file()`.
    pub fn mark_corrupt(&self) {
        if self
            .corrupt
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
        {
            tracing::error!("{}: database flagged as corrupt", self.label);
            self.fire_corruption_callback();
        }
    }

    /// Cloneable handle to the corruption flag. Used by host crates to query
    /// state from a shared callback closure without holding a `DbPool` clone
    /// (which would form a cycle through `on_corruption_change`).
    pub fn corrupt_flag(&self) -> Arc<AtomicBool> {
        self.corrupt.clone()
    }

    /// Cloneable handle to the current DB path. The path can change across
    /// `reopen()`, so callbacks that need to derive sibling paths (e.g. a
    /// `.bak` next to the DB) should hold this and read on each fire. Holding
    /// the handle (rather than a `DbPool` clone) avoids a reference cycle
    /// through `on_corruption_change`.
    pub fn db_path_handle(&self) -> Arc<std::sync::RwLock<PathBuf>> {
        self.db_path.clone()
    }

    /// Register (or replace) the callback fired on corruption-flag transitions.
    /// Fires only on actual false→true (`mark_corrupt`) and true→false
    /// (successful `reopen`) edges.
    pub fn set_corruption_callback<F>(&self, cb: F)
    where
        F: Fn() + Send + Sync + 'static,
    {
        if let Ok(mut guard) = self.on_corruption_change.write() {
            *guard = Some(Box::new(cb));
        }
    }

    fn fire_corruption_callback(&self) {
        if let Ok(guard) = self.on_corruption_change.read()
            && let Some(cb) = guard.as_ref()
        {
            cb();
        }
    }

    /// Get the current DB file path.
    pub fn db_path(&self) -> PathBuf {
        self.db_path.read().expect("db_path lock poisoned").clone()
    }

    /// Check if the DB file still exists on disk.
    pub fn db_file_exists(&self) -> bool {
        self.db_path.read().expect("db_path lock poisoned").exists()
    }

    /// Check if a `<db>.bak` sibling exists next to the current DB file.
    /// Re-reads the path each call so it stays correct across `reopen()`.
    pub fn backup_path_exists(&self) -> bool {
        self.db_path
            .read()
            .expect("db_path lock poisoned")
            .with_extension("db.bak")
            .exists()
    }
}

fn log_slow_op(
    label: &'static str,
    kind: &'static str,
    elapsed: std::time::Duration,
    timeout: std::time::Duration,
    caller: &'static std::panic::Location<'static>,
) {
    if elapsed < SLOW_OP_LOG_THRESHOLD {
        return;
    }
    tracing::warn!(
        caller = %format_caller(caller),
        elapsed_ms = elapsed.as_millis(),
        timeout_ms = timeout.as_millis(),
        "{label}: {kind} slow operation"
    );
}

fn format_caller(caller: &std::panic::Location<'_>) -> String {
    format!("{}:{}", caller.file(), caller.line())
}

/// Inspect the connection's most recent error code and flag the pool as
/// corrupt for any code that means "this file is unusable as a SQLite DB."
///
/// We look at both the primary code (`SQLITE_CORRUPT` 11) and `SQLITE_NOTADB`
/// (26). The latter fires when the 16-byte magic header at the start of the
/// file doesn't match — e.g. a partial write, a torn page on power loss, or
/// (in our test harness) `dd` clobbering page 1.
fn check_for_corruption(conn: &rusqlite::Connection, pool: &DbPool) {
    // SAFETY: sqlite3_errcode reads the error code of the most recent API call
    // on this connection. It's a single integer read from the db handle struct
    // — no side effects, no memory issues.
    let rc = unsafe { rusqlite::ffi::sqlite3_errcode(conn.handle()) };
    if rc == rusqlite::ffi::SQLITE_CORRUPT || rc == rusqlite::ffi::SQLITE_NOTADB {
        pool.mark_corrupt();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use replay_control_core::error::{Error, Result as CoreResult};
    use std::sync::atomic::AtomicU32;
    use std::sync::mpsc;
    use tokio::sync::oneshot;

    /// Test opener that creates a `kv` table on first open. Idempotent
    /// across reopens.
    fn test_opener(path: &Path) -> CoreResult<rusqlite::Connection> {
        let conn = sqlite::open_connection(path, "test_db")
            .map_err(|e| Error::Other(format!("open: {e}")))?;
        conn.execute_batch("CREATE TABLE IF NOT EXISTS kv (k TEXT PRIMARY KEY, v TEXT);")
            .map_err(|e| Error::Other(format!("create: {e}")))?;
        Ok(conn)
    }

    fn build_test_pool(tmp: &tempfile::TempDir) -> DbPool {
        build_test_pool_with(tmp, 1)
    }

    fn build_test_pool_with(tmp: &tempfile::TempDir, read_size: usize) -> DbPool {
        let path = tmp.path().join("test.db");
        let _ = test_opener(&path).unwrap();
        DbPool::new(path, "test_db", test_opener, read_size).expect("pool::new")
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn read_write_roundtrip() {
        let tmp = tempfile::tempdir().unwrap();
        let pool = build_test_pool(&tmp);

        let written = pool
            .try_write(|conn| conn.execute("INSERT INTO kv VALUES ('greeting', 'hello')", []))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(written, 1);

        let value: Option<String> = pool
            .read(|conn| {
                conn.query_row("SELECT v FROM kv WHERE k = 'greeting'", [], |r| r.get(0))
                    .ok()
            })
            .await
            .flatten();
        assert_eq!(value.as_deref(), Some("hello"));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn custom_write_timeout_allows_known_slow_maintenance_write() {
        let tmp = tempfile::tempdir().unwrap();
        let pool = build_test_pool(&tmp);

        let result = pool
            .try_write_with_timeout(std::time::Duration::from_millis(250), |conn| {
                std::thread::sleep(std::time::Duration::from_millis(50));
                conn.execute("INSERT INTO kv VALUES ('slow', 'ok')", [])
            })
            .await
            .unwrap()
            .unwrap();

        assert_eq!(result, 1);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn custom_write_timeout_reports_timeout() {
        let tmp = tempfile::tempdir().unwrap();
        let pool = build_test_pool(&tmp);

        let result = pool
            .try_write_with_timeout(std::time::Duration::from_millis(5), |_| {
                std::thread::sleep(std::time::Duration::from_millis(75));
            })
            .await;

        assert!(
            matches!(result, Err(DbError::Timeout(timeout)) if timeout == std::time::Duration::from_millis(5))
        );
        assert_eq!(pool.metrics().writes_timed_out, 1);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn closed_pool_returns_none() {
        let pool = DbPool::new_closed("test_db");
        assert!(pool.read(|_| 1u32).await.is_none());
        assert!(matches!(
            pool.try_write(|_| 1u32).await,
            Err(DbError::Closed)
        ));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn deferred_pool_can_reopen() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("deferred.db");
        let pool = DbPool::new_deferred("test_db", test_opener, 2, 2048, 1024);

        assert!(pool.read(|_| 1u32).await.is_none());
        assert!(matches!(
            pool.try_write(|_| 1u32).await,
            Err(DbError::Closed)
        ));

        assert!(pool.reopen(&path).await);
        assert_eq!(pool.db_path(), path);

        let value = pool
            .read(|conn| conn.query_row("SELECT 1", [], |r| r.get::<_, i64>(0)))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(value, 1);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn multi_slot_reads_run_in_parallel() {
        // With a 3-slot read pool, a long-running read must not block
        // concurrent short reads — that's the WAL-concurrency win that
        // lets SSR fan-out (3+ server fns per page) complete in parallel
        // instead of serialising on a single connection mutex.
        let tmp = tempfile::tempdir().unwrap();
        let pool = build_test_pool_with(&tmp, 3);

        let slow = pool.clone();
        let slow_handle = tokio::spawn(async move {
            slow.read(|conn| {
                std::thread::sleep(std::time::Duration::from_millis(400));
                let _ = conn.query_row("SELECT 1", [], |r| r.get::<_, i64>(0));
            })
            .await
        });

        // Give the slow read a head start so it's holding its connection.
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        let hot_started = std::time::Instant::now();
        let hot = pool
            .read(|conn| conn.query_row("SELECT 1", [], |r| r.get::<_, i64>(0)).ok())
            .await
            .flatten();
        let hot_elapsed = hot_started.elapsed();
        assert_eq!(hot, Some(1));
        assert!(
            hot_elapsed < std::time::Duration::from_millis(200),
            "fast read should not have queued behind the slow one; took {hot_elapsed:?}"
        );
        let _ = slow_handle.await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn metrics_track_reads_writes_and_gate_blocks() {
        let tmp = tempfile::tempdir().unwrap();
        let pool = delete_pool(&tmp);

        // Baseline: a fresh pool starts at zero.
        let m0 = pool.metrics();
        assert_eq!(m0.reads_started, 0);
        assert_eq!(m0.writes_started, 0);
        assert_eq!(m0.gate_blocked_reads, 0);

        pool.read(|_| 1u32).await.unwrap();
        pool.try_write(|_| 1u32).await.unwrap();

        let m1 = pool.metrics();
        assert_eq!(m1.reads_started, 1);
        assert_eq!(m1.reads_completed, 1);
        assert_eq!(m1.writes_started, 1);
        assert_eq!(m1.writes_completed, 1);
        assert_eq!(m1.gate_blocked_reads, 0);

        // Gate-blocked read increments both gate_blocked_reads and the
        // appropriate "returned None" counter.
        let gate = pool.journal_gate.write().await;
        assert!(pool.read(|_| 1u32).await.is_none());
        let m2 = pool.metrics();
        assert_eq!(m2.gate_blocked_reads, 1);
        assert!(m2.reads_returned_none >= 1);
        drop(gate);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn close_then_read_returns_none() {
        let tmp = tempfile::tempdir().unwrap();
        let pool = build_test_pool(&tmp);
        // Sanity: works before close.
        assert_eq!(pool.read(|_| 42u32).await, Some(42));
        pool.close().await;
        assert!(pool.read(|_| 42u32).await.is_none());
        assert!(matches!(
            pool.try_write(|_| 42u32).await,
            Err(DbError::Closed)
        ));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn reopen_after_close_resumes_traffic() {
        let tmp = tempfile::tempdir().unwrap();
        let pool = build_test_pool(&tmp);
        pool.try_write(|conn| conn.execute("INSERT INTO kv VALUES ('a', '1')", []))
            .await
            .unwrap()
            .unwrap();
        pool.close().await;
        assert!(pool.read(|_| 1u32).await.is_none());

        // Reopen at the same storage root (the opener resolves the path).
        // The opener's `path` arg is the *storage root*; our test_opener
        // ignores that distinction and uses whatever it was given, so we
        // pass tmp's path verbatim.
        let opened = pool.reopen(&tmp.path().join("test.db")).await;
        assert!(opened, "reopen should succeed for valid DB");

        let value: Option<String> = pool
            .read(|conn| {
                conn.query_row("SELECT v FROM kv WHERE k = 'a'", [], |r| r.get(0))
                    .ok()
            })
            .await
            .flatten();
        assert_eq!(value.as_deref(), Some("1"));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn mark_corrupt_flips_flag_and_closes() {
        let tmp = tempfile::tempdir().unwrap();
        let pool = build_test_pool(&tmp);
        assert!(!pool.is_corrupt());

        pool.mark_corrupt();

        assert!(pool.is_corrupt());
        assert!(pool.read(|_| 1u32).await.is_none());
        assert!(matches!(
            pool.try_write(|_| 1u32).await,
            Err(DbError::Corrupt)
        ));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn corruption_callback_fires_on_transitions_only() {
        let tmp = tempfile::tempdir().unwrap();
        let pool = build_test_pool(&tmp);

        let calls = Arc::new(AtomicU32::new(0));
        {
            let calls = calls.clone();
            pool.set_corruption_callback(move || {
                calls.fetch_add(1, Ordering::Relaxed);
            });
        }
        assert_eq!(calls.load(Ordering::Relaxed), 0);

        pool.mark_corrupt();
        assert_eq!(calls.load(Ordering::Relaxed), 1, "false→true fires once");

        pool.mark_corrupt();
        assert_eq!(
            calls.load(Ordering::Relaxed),
            1,
            "idempotent re-mark does not re-fire"
        );

        let opened = pool.reopen(&tmp.path().join("test.db")).await;
        assert!(opened, "true→false fires once");
        assert_eq!(calls.load(Ordering::Relaxed), 2, "true→false fires once");

        let opened = pool.reopen(&tmp.path().join("test.db")).await;
        assert!(opened);
        assert_eq!(
            calls.load(Ordering::Relaxed),
            2,
            "reopen on healthy pool does not re-fire"
        );
    }

    // Force the real nolock open path even on a WAL-capable CI filesystem.
    fn delete_pool(tmp: &tempfile::TempDir) -> DbPool {
        let pool = DbPool::new_deferred("test_db", test_opener, 2, 2048, 2048);
        pool.install_pools(&tmp.path().join("test.db"), JournalMode::Delete)
            .unwrap();
        pool
    }

    // The caller can pause a blocking SQLite operation at a known point without sleeps.
    fn pause() -> (
        impl FnOnce() + Send,
        oneshot::Receiver<()>,
        mpsc::Sender<()>,
    ) {
        let (started, ready) = oneshot::channel();
        let (resume, wait) = mpsc::channel();
        let block = move || {
            started.send(()).unwrap();
            wait.recv_timeout(Duration::from_secs(5)).unwrap();
        };
        (block, ready, resume)
    }

    #[tokio::test]
    async fn delete_writer_waits_for_existing_reader_and_rejects_new_reads() {
        let tmp = tempfile::tempdir().unwrap();
        let pool = delete_pool(&tmp);
        let reader = pool.clone();
        let (block, ready, resume) = pause();
        let read = tokio::spawn(async move { reader.try_read(move |_| block()).await });
        ready.await.unwrap();
        assert!(pool.try_read(|_| ()).await.is_ok());

        let write = pool.try_write(|_| ());
        tokio::pin!(write);
        tokio::select! {
            biased;
            result = &mut write => panic!("writer overlapped reader: {result:?}"),
            _ = tokio::task::yield_now() => {}
        }
        assert!(matches!(pool.try_read(|_| ()).await, Err(DbError::Busy)));
        resume.send(()).unwrap();
        read.await.unwrap().unwrap();
        write.await.unwrap();
        assert!(pool.try_read(|_| ()).await.is_ok());
    }

    #[tokio::test]
    async fn cancelled_reader_keeps_writer_out_until_sqlite_returns() {
        let tmp = tempfile::tempdir().unwrap();
        let pool = delete_pool(&tmp);
        let reader = pool.clone();
        let (block, ready, resume) = pause();
        let task = tokio::spawn(async move { reader.try_read(move |_| block()).await });
        ready.await.unwrap();
        task.abort();
        assert!(task.await.unwrap_err().is_cancelled());
        assert!(pool.journal_gate.try_write().is_err());
        resume.send(()).unwrap();
        pool.try_write(|_| ()).await.unwrap();
    }

    #[tokio::test]
    async fn queued_delete_writer_keeps_rollback_journal_until_commit() {
        let tmp = tempfile::tempdir().unwrap();
        let pool = delete_pool(&tmp);
        let (block, ready, resume) = pause();
        let first = pool.clone();
        let writer = tokio::spawn(async move { first.try_write(move |_| block()).await });
        ready.await.unwrap();

        let (block, ready, finish) = pause();
        let second = pool.try_write(move |conn| {
            conn.execute_batch("PRAGMA cache_size=2; CREATE TABLE data(value BLOB)")
                .unwrap();
            let tx = conn.transaction().unwrap();
            // Spill dirty pages so a competing nolock read could roll back the live journal.
            tx.execute("INSERT INTO data VALUES (zeroblob(200000))", [])
                .unwrap();
            block();
            tx.commit()
        });
        tokio::pin!(second);
        tokio::select! {
            biased;
            result = &mut second => panic!("second writer ran early: {result:?}"),
            _ = tokio::task::yield_now() => {}
        }
        resume.send(()).unwrap();
        writer.await.unwrap().unwrap();
        tokio::select! {
            result = &mut second => panic!("write finished before commit: {result:?}"),
            result = ready => result.unwrap(),
        }
        let journal = tmp.path().join("test.db-journal");
        assert!(journal.exists());
        let read = pool
            .try_read(|c| c.query_row("SELECT count(*) FROM data", [], |r| r.get::<_, i64>(0)))
            .await;
        assert!(matches!(read, Err(DbError::Busy)));
        assert!(journal.exists());
        finish.send(()).unwrap();
        second.await.unwrap().unwrap();
        assert!(pool.close().await);
        let db = JournalMode::Delete
            .open(&tmp.path().join("test.db"), "test")
            .unwrap();
        let check: String = db
            .query_row("PRAGMA integrity_check", [], |r| r.get(0))
            .unwrap();
        assert_eq!(check, "ok");
        let size: i64 = db
            .query_row("SELECT length(value) FROM data", [], |r| r.get(0))
            .unwrap();
        assert_eq!(size, 200000);
    }

    #[tokio::test]
    async fn timed_out_write_stays_exclusive_and_blocks_reopen_until_finished() {
        let tmp = tempfile::tempdir().unwrap();
        let pool = delete_pool(&tmp);
        let (block, ready, resume) = pause();
        let writer = pool.clone();
        let write = tokio::spawn(async move {
            writer
                .try_write_with_timeout(Duration::from_millis(100), move |_| block())
                .await
        });
        ready.await.unwrap();
        assert!(matches!(write.await.unwrap(), Err(DbError::Timeout(_))));
        assert!(matches!(pool.try_read(|_| ()).await, Err(DbError::Busy)));
        let path = pool.db_path();
        let reopen = pool.reopen(&path);
        tokio::pin!(reopen);
        tokio::select! {
            biased;
            _ = &mut reopen => panic!("reopened with a live write"),
            _ = tokio::task::yield_now() => {}
        }
        resume.send(()).unwrap();
        assert!(reopen.await);
        assert!(pool.try_read(|_| ()).await.is_ok());
    }

    #[test]
    fn db_path_and_db_file_exists_track_state() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("nope.db");
        let pool = DbPool::new_closed("test_db");
        // Closed pool starts with empty path and no file.
        assert!(!pool.db_file_exists());
        // db_path() reflects whatever was set at construction.
        assert_eq!(pool.db_path(), PathBuf::new());
        // Sanity: helper doesn't blow up on a non-existent path either.
        assert!(!path.exists());
    }

    // Invariant tests — each maps to a real regression.

    /// Every commit is visible to every concurrent reader, even ones whose
    /// connection deadpool created lazily. Locks in the WAL-unlink fix.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn concurrent_writes_visible_to_all_readers() {
        let tmp = tempfile::tempdir().unwrap();
        let pool = build_test_pool_with(&tmp, 3);

        // Force lazy connection creation by holding several reads
        // concurrently. The first commit happens here.
        pool.try_write(|conn| conn.execute("INSERT INTO kv VALUES ('seed', 'one')", []))
            .await
            .unwrap()
            .unwrap();

        let reads: Vec<_> = (0..6)
            .map(|_| {
                let p = pool.clone();
                tokio::spawn(async move {
                    p.read(|conn| {
                        conn.query_row("SELECT v FROM kv WHERE k = 'seed'", [], |r| {
                            r.get::<_, String>(0)
                        })
                        .ok()
                    })
                    .await
                    .flatten()
                })
            })
            .collect();

        for r in reads {
            assert_eq!(
                r.await.unwrap().as_deref(),
                Some("one"),
                "every reader, even ones whose connection deadpool created \
                 lazily, must see committed writes"
            );
        }

        // Second commit, then read again — a fresh post-commit fan-out.
        pool.try_write(|conn| conn.execute("UPDATE kv SET v = 'two' WHERE k = 'seed'", []))
            .await
            .unwrap()
            .unwrap();

        let reads: Vec<_> = (0..6)
            .map(|_| {
                let p = pool.clone();
                tokio::spawn(async move {
                    p.read(|conn| {
                        conn.query_row("SELECT v FROM kv WHERE k = 'seed'", [], |r| {
                            r.get::<_, String>(0)
                        })
                        .ok()
                    })
                    .await
                    .flatten()
                })
            })
            .collect();
        for r in reads {
            assert_eq!(
                r.await.unwrap().as_deref(),
                Some("two"),
                "post-commit fan-out reads must observe the latest write"
            );
        }
    }

    /// `reset_to_empty` drains in-flight reads before unlinking files.
    /// This is the primitive `rebuild_corrupt_library` and friends must
    /// use — the previous `pool.close(); delete_db_files(); reopen()`
    /// dance unlinked while live `Object`s held the inode.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn reset_to_empty_blocks_until_drain() {
        let tmp = tempfile::tempdir().unwrap();
        let pool = build_test_pool_with(&tmp, 2);

        pool.try_write(|conn| conn.execute("INSERT INTO kv VALUES ('a', '1')", []))
            .await
            .unwrap()
            .unwrap();

        // Long-running read in flight.
        let pool_for_read = pool.clone();
        let read = tokio::spawn(async move {
            pool_for_read
                .read(|conn| {
                    std::thread::sleep(std::time::Duration::from_millis(250));
                    conn.query_row("SELECT v FROM kv WHERE k = 'a'", [], |r| {
                        r.get::<_, String>(0)
                    })
                    .ok()
                })
                .await
                .flatten()
        });

        // Give the read a head start so it's holding its connection.
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;

        let reset_started = std::time::Instant::now();
        let ok = pool.reset_to_empty().await;
        let reset_elapsed = reset_started.elapsed();

        assert!(ok, "reset_to_empty should succeed against valid path");
        // The read must have finished cleanly (drain semantics) and seen
        // the row that existed *before* the reset.
        assert_eq!(read.await.unwrap().as_deref(), Some("1"));
        // And reset must have actually waited for it (>~150ms remaining).
        assert!(
            reset_elapsed >= std::time::Duration::from_millis(150),
            "reset should have drained the 250ms read before unlinking; \
             took only {reset_elapsed:?}"
        );

        // Post-reset the kv table is empty (schema preserved by opener).
        let row: Option<String> = pool
            .read(|conn| {
                conn.query_row("SELECT v FROM kv WHERE k = 'a'", [], |r| r.get(0))
                    .ok()
            })
            .await
            .flatten();
        assert_eq!(row, None, "reset_to_empty must clear the user data");
    }

    /// SQLite handles its own WAL recovery on first open in WAL mode.
    /// The pool's `recover_after_unclean_shutdown` is the
    /// cross-FS-mode-migration safety net, *not* the path that recovers
    /// committed-but-not-checkpointed writes — those are recovered by
    /// SQLite itself when the next process opens the DB.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn crash_recovery_simulation() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("crash.db");
        // Pre-create the schema so the pool's warmup connection sees a
        // usable DB. In production this is `LibraryDb::open_at` running
        // before `DbPool::new`.
        let _ = test_opener(&path).unwrap();

        {
            let pool = DbPool::new(path.clone(), "crash", test_opener, 1).unwrap();
            pool.try_write(|conn| {
                conn.execute("INSERT INTO kv VALUES ('survive_crash', 'committed')", [])
            })
            .await
            .unwrap()
            .unwrap();
            // Drop without checkpoint — the row lives in the WAL only.
            // Simulates a process crash between commit and checkpoint.
            drop(pool);
        }

        // New "process" opens the same file. Must observe the committed row.
        let pool = DbPool::new(path, "crash", test_opener, 1).unwrap();
        let row: Option<String> = pool
            .read(|conn| {
                conn.query_row("SELECT v FROM kv WHERE k = 'survive_crash'", [], |r| {
                    r.get(0)
                })
                .ok()
            })
            .await
            .flatten();
        assert_eq!(
            row.as_deref(),
            Some("committed"),
            "committed-but-not-checkpointed row must survive a process \
             restart — SQLite rolls forward the WAL on first open"
        );
    }

    /// Gate-blocked reads return `Err(DbError::Busy)` via `try_read`,
    /// not `Ok(default)`. This is the typed signal that destructive
    /// cascade code (e.g. is-empty checks) needs to distinguish "skip"
    /// from "library is empty".
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn gate_blocked_read_returns_typed_error() {
        let tmp = tempfile::tempdir().unwrap();
        let pool = delete_pool(&tmp);

        // Manually activate the gate to simulate a write in progress.
        let _gate = pool.journal_gate.write().await;
        let result = pool.try_read(|_| 1u32).await;
        assert!(
            matches!(result, Err(DbError::Busy)),
            "try_read must surface Busy as a typed error, never silently default; got {result:?}"
        );
    }

    /// Closed pool returns `Err(DbError::Closed)` from `try_read`.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn closed_pool_try_read_returns_typed_error() {
        let pool = DbPool::new_closed("test_db");
        let result = pool.try_read(|_| 1u32).await;
        assert!(
            matches!(result, Err(DbError::Closed)),
            "closed pool must return Err(Closed), not Err(Op); got {result:?}"
        );
    }

    /// Corrupt pool returns `Err(DbError::Corrupt)` from `try_read`/`try_write`.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn corrupt_pool_try_read_returns_typed_error() {
        let tmp = tempfile::tempdir().unwrap();
        let pool = build_test_pool(&tmp);
        pool.mark_corrupt();
        let r = pool.try_read(|_| 1u32).await;
        assert!(matches!(r, Err(DbError::Corrupt)), "got {r:?}");
        let w = pool.try_write(|_| 1u32).await;
        assert!(matches!(w, Err(DbError::Corrupt)), "got {w:?}");
    }

    /// The auto-gate is conditional on journal mode: WAL pools never
    /// activate the gate from `try_write()`. This test runs on whatever FS
    /// the temp dir lives on — typically ext4 in CI, so WAL — and
    /// asserts a write doesn't briefly block reads.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn wal_writes_do_not_block_concurrent_reads() {
        let tmp = tempfile::tempdir().unwrap();
        let pool = build_test_pool_with(&tmp, 2);

        // Skip on filesystems that fall back to DELETE mode (e.g. NFS).
        let path = tmp.path().to_path_buf();
        if !crate::storage::supports_wal(&path) {
            eprintln!("skipping wal_writes_do_not_block_concurrent_reads on non-WAL FS");
            return;
        }

        // Long-running write — 200ms inside the closure.
        let writer_pool = pool.clone();
        let writer = tokio::spawn(async move {
            writer_pool
                .try_write(|conn| {
                    std::thread::sleep(std::time::Duration::from_millis(200));
                    conn.execute("INSERT INTO kv VALUES ('w', 'late')", [])
                })
                .await
        });

        // Give the write time to enter the closure.
        tokio::time::sleep(std::time::Duration::from_millis(40)).await;

        let read_started = std::time::Instant::now();
        let result = pool.try_read(|_| 1u32).await;
        let read_elapsed = read_started.elapsed();
        assert!(
            matches!(result, Ok(1)),
            "WAL pool must not gate the read; got {result:?}"
        );
        assert!(
            read_elapsed < std::time::Duration::from_millis(120),
            "WAL read must overlap with the write, not queue behind it; took {read_elapsed:?}"
        );
        let _ = writer.await;
    }
}

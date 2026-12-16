//! SQLite storage: connection topology, pragmas, embedded migrations.
//!
//! Topology: one writer connection guarded by a mutex (all mutations are
//! serialized, which removes write contention and lock-ordering risk) plus a
//! small pool of read connections used by list queries. WAL mode lets readers
//! run concurrently with the writer.

use std::sync::{Arc, Mutex, MutexGuard};

/// A mutex guard that owns an `Arc` to the mutex it guards, so the guard can
/// outlive any local borrow of the pool structure. Poisoned locks are handled
/// by the caller via `unwrap_or_else`.
pub type ArcMutexGuard<'a, T> = ArcMutexGuardImpl<'a, T>;

pub struct ArcMutexGuardImpl<'a, T> {
    _owner: Arc<()>,
    guard: MutexGuard<'a, T>,
}

impl<'a, T> ArcMutexGuardImpl<'a, T> {
    fn new(mutex: &'a Arc<Mutex<T>>) -> Self {
        let guard = mutex
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        ArcMutexGuardImpl {
            _owner: Arc::new(()),
            guard,
        }
    }
}

impl<'a, T> std::ops::Deref for ArcMutexGuardImpl<'a, T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.guard
    }
}

impl<'a, T> std::ops::DerefMut for ArcMutexGuardImpl<'a, T> {
    fn deref_mut(&mut self) -> &mut T {
        &mut self.guard
    }
}

use rusqlite::{Connection, OpenFlags};

use crate::error::{AppError, Result};

/// Opens (creating if needed) the database file and configures the connection.
pub fn open(path: &str) -> Result<Connection> {
    prepare_parent_dir(path)?;
    let conn = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE,
    )
    .map_err(|e| AppError::Internal(format!("cannot open database: {e}")))?;
    conn.execute_batch(
        "PRAGMA journal_mode=WAL;
         PRAGMA synchronous=NORMAL;
         PRAGMA foreign_keys=ON;
         PRAGMA busy_timeout=5000;
         PRAGMA cache_size=-2000;",
    )
    .map_err(|e| AppError::Internal(format!("database pragma setup failed: {e}")))?;
    Ok(conn)
}

/// Applies the embedded migrations. Called once on start, inside one
/// connection; each migration file is idempotent (`CREATE ... IF NOT EXISTS`).
pub fn migrate(connection: &Connection) -> Result<()> {
    let schema = include_str!("migrations/0001_init.sql");
    connection
        .execute_batch(schema)
        .map_err(|e| AppError::Internal(format!("migration failed: {e}")))?;
    log::info!("database schema is up to date");
    Ok(())
}

/// The SQLite connection bundle shared by every request handler:
/// a single writer plus a small pool of read connections.
pub struct Database {
    writer: Arc<Mutex<Connection>>,
    readers: Arc<Vec<Arc<Mutex<Connection>>>>,
    read_cursor: std::sync::atomic::AtomicUsize,
}

impl Database {
    /// Opens the writer and the configured number of read connections.
    pub fn open_with_pool(path: &str, read_pool_size: usize) -> Result<Self> {
        let writer = open(path)?;
        let mut readers = Vec::with_capacity(read_pool_size);
        for _ in 0..read_pool_size {
            readers.push(Mutex::new(open(path)?));
        }
        let readers = readers.into_iter().map(Arc::new).collect::<Vec<_>>();
        Ok(Database {
            writer: Arc::new(Mutex::new(writer)),
            readers: Arc::new(readers),
            read_cursor: std::sync::atomic::AtomicUsize::new(0),
        })
    }

    /// Locks the single writer connection. Poisoned locks are recovered instead
    /// of panicking: the mutex only protects connection state.
    pub fn writer(&self) -> Result<ArcMutexGuard<'_, Connection>> {
        Ok(ArcMutexGuard::new(&self.writer))
    }

    /// Borrows a read connection from the pool (round-robin).
    pub fn reader(&self) -> Result<ArcMutexGuard<'_, Connection>> {
        if self.readers.is_empty() {
            return self.writer();
        }
        // Round-robin over the pool. The returned guard owns a clone of the
        // Arc pointing at the chosen connection, so its lifetime is tied to
        // the guard, not to a local borrow.
        let index = self
            .read_cursor
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            % self.readers.len();
        Ok(ArcMutexGuard::new(&self.readers[index]))
    }
}

fn prepare_parent_dir(path: &str) -> Result<()> {
    if let Some(parent) = std::path::Path::new(path).parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(|e| {
                AppError::Internal(format!("cannot create database directory: {e}"))
            })?;
        }
    }
    Ok(())
}

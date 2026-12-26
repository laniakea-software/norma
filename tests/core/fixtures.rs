use std::path::PathBuf;

use norma_lib::services::db::Database;

/// A throw-away database that is migrated on open and cleaned up on drop.
pub struct TestDb {
    pub db: Database,
    dir: PathBuf,
}

impl TestDb {
    /// Create a fresh database in a temp dir, run migrations, and return it.
    pub fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("norma-test-{}-{}", tag, std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let db = Database::open(&dir.join("norma.db"), None).unwrap();
        Self { db, dir }
    }

    /// The database file path.
    pub fn path(&self) -> PathBuf {
        self.dir.join("norma.db")
    }
}

impl Drop for TestDb {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

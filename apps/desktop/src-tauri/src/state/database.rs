//! The store handle and per-watch area cache.

use super::*;

impl AppState {
    /// The open store.
    ///
    /// # Errors
    ///
    /// [`CommandError::Store`] when SQLite cannot be opened.
    pub fn database(&self) -> CommandResult<Arc<Mutex<Database>>> {
        let existing = self.lock().database.clone();
        if let Some(database) = existing {
            return Ok(database);
        }
        let opened = Arc::new(Mutex::new(Database::open_default()?));
        self.lock().database = Some(Arc::clone(&opened));
        Ok(opened)
    }

    /// Runs one query under the store lock.
    ///
    /// # Errors
    ///
    /// Whatever the query reports.
    pub fn with_database<T>(
        &self,
        query: impl FnOnce(&Database) -> CommandResult<T>,
    ) -> CommandResult<T> {
        let database = self.database()?;
        let guard = database
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        query(&guard)
    }

    /// The cache for one watch.
    ///
    /// # Errors
    ///
    /// [`CommandError::Store`] when the store cannot be opened.
    pub fn cache(&self, device_address: &str) -> CommandResult<AreaCache> {
        let database = self.database()?;
        let data_dir = {
            let guard = database
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            guard.data_dir().to_path_buf()
        };
        Ok(AreaCache::new(&data_dir, device_address))
    }

    /// The last finished run in the watch's own sync log.
    pub(super) fn cached_last_sync(&self, address: &str) -> Option<LastSyncStatus> {
        let cache = self.cache(address).ok()?;
        queries::sync_log(&cache, 1)
            .into_iter()
            .next()
            .map(|run| last_sync_status(&run))
    }
}

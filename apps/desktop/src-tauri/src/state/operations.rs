//! The one-watch-operation slot and the sync cancellation handle.

use super::*;

impl AppState {
    /// Marks a sync as running and returns the cancel receiver for it.
    ///
    /// # Errors
    ///
    /// [`CommandError::SyncAlreadyRunning`] when another sync owns the app, and
    /// [`CommandError::UploadAlreadyRunning`] when a music upload does.
    pub fn begin_sync(&self) -> CommandResult<oneshot::Receiver<()>> {
        let mut inner = self.lock();
        ensure_operation_slot(&inner)?;
        let (sender, receiver) = oneshot::channel();
        inner.active_operation = Some(ActiveOperation {
            kind: WatchOperationKind::Sync,
            cancel: Some(sender),
        });
        Ok(receiver)
    }

    /// Claims the watch's one operation slot for a pairing attempt.
    ///
    /// # Errors
    ///
    /// The busy error of whichever operation already owns the watch.
    pub fn begin_pair(self: &Arc<Self>) -> CommandResult<WatchOperationLease> {
        self.begin_watch_operation(WatchOperationKind::Pair)
    }

    /// Claims the watch's one operation slot for a music upload.
    ///
    /// The returned lease releases the slot when it is dropped, so every early return in the command
    /// frees it. A sync that is already reading or another upload keeps the caller out before a
    /// Bluetooth connection is opened.
    ///
    /// # Errors
    ///
    /// [`CommandError::SyncAlreadyRunning`] when a sync owns the app,
    /// [`CommandError::UploadAlreadyRunning`] when another upload does, and
    /// [`CommandError::MusicDeleteAlreadyRunning`] when a music delete does.
    pub fn begin_upload(self: &Arc<Self>) -> CommandResult<WatchOperationLease> {
        self.begin_watch_operation(WatchOperationKind::Upload)
    }

    /// Claims the watch's one operation slot for one music delete batch.
    ///
    /// Same lease semantics as [`Self::begin_upload`]: every return path frees the slot, and the
    /// claim happens before a Bluetooth connection opens.
    ///
    /// # Errors
    ///
    /// The error of the operation that already owns the slot: [`CommandError::SyncAlreadyRunning`],
    /// [`CommandError::UploadAlreadyRunning`] or [`CommandError::MusicDeleteAlreadyRunning`].
    pub fn begin_manage(self: &Arc<Self>) -> CommandResult<WatchOperationLease> {
        self.begin_watch_operation(WatchOperationKind::Manage)
    }

    /// Claims the watch's one operation slot for one watchface activate/delete.
    ///
    /// Same lease semantics as [`Self::begin_manage`]: the command may have many early returns
    /// between the cached checks and the session, and dropping the lease frees the slot each time.
    ///
    /// # Errors
    ///
    /// The error of the operation that already owns the slot: [`CommandError::SyncAlreadyRunning`],
    /// [`CommandError::UploadAlreadyRunning`], [`CommandError::MusicDeleteAlreadyRunning`] or
    /// [`CommandError::WatchfaceAlreadyRunning`].
    pub fn begin_watchface_manage(self: &Arc<Self>) -> CommandResult<WatchOperationLease> {
        self.begin_watch_operation(WatchOperationKind::WatchfaceManage)
    }

    /// Claims the watch's one operation slot for one event-alarm update.
    ///
    /// Same lease semantics as [`Self::begin_manage`]: the command has early returns before and
    /// after the write, and dropping the lease frees the slot each time.
    ///
    /// # Errors
    ///
    /// The busy error of the operation that already owns the slot.
    pub fn begin_alarm_manage(self: &Arc<Self>) -> CommandResult<WatchOperationLease> {
        self.begin_watch_operation(WatchOperationKind::AlarmManage)
    }

    /// Refuses an account-setting change while a sync, upload or delete owns the watch.
    ///
    /// # Errors
    ///
    /// The same busy error the operation commands report, named after the current owner.
    pub fn ensure_watch_idle(&self) -> CommandResult<()> {
        let inner = self.lock();
        ensure_operation_slot(&inner)
    }

    /// How many saved watches have a credential fingerprint that does not match `account_id`.
    ///
    /// Only persistent and pending auth records count; the client identity and peer identity do
    /// not carry an account fingerprint. The result is a watch count, never a credential or id.
    ///
    /// # Errors
    ///
    /// [`CommandError::Credentials`] when the credential file cannot be read.
    pub fn pairings_affected_by(&self, account_id: &str) -> CommandResult<u32> {
        let Some(store) = self.lock().live_credentials.clone() else {
            return Ok(0);
        };
        let expected = account_fingerprint(account_id);
        let affected = mismatched_addresses(&store, &expected)?;
        Ok(u32::try_from(affected.len()).unwrap_or(u32::MAX))
    }

    /// Whether one watch's saved credential belongs to another account than the configured one.
    ///
    /// A malformed record or a missing account id reads as "no mismatch"; the pairing logic still
    /// reports whatever the slots contain.
    #[must_use]
    pub fn account_mismatch_for(&self, address: &str) -> bool {
        if self.is_demo() {
            return false;
        }
        let Some(expected) = configured_account_fingerprint() else {
            return false;
        };
        let Some(store) = self.lock().live_credentials.clone() else {
            return false;
        };
        [
            CredentialSlot::PersistentAuthCredential,
            CredentialSlot::PendingAuthCredential,
        ]
        .into_iter()
        .filter_map(|slot| store.read(slot, Some(address)).ok().flatten())
        .filter_map(|bytes| AuthCredentialRecord::decode(&bytes).ok())
        .any(|record| record.account_fingerprint != expected)
    }

    pub(super) fn begin_watch_operation(
        self: &Arc<Self>,
        kind: WatchOperationKind,
    ) -> CommandResult<WatchOperationLease> {
        {
            let mut inner = self.lock();
            ensure_operation_slot(&inner)?;
            inner.active_operation = Some(ActiveOperation { kind, cancel: None });
        }
        Ok(WatchOperationLease {
            state: Arc::clone(self),
            kind,
        })
    }

    /// Signals the running sync to stop between areas.
    ///
    /// The ownership marker stays until [`Self::finish_sync`], so replacement work is still rejected
    /// while the old run closes its link and writes its final state.
    ///
    /// # Errors
    ///
    /// Never in this build; an already-cancelled or absent run is a no-op.
    pub fn cancel_sync(&self) -> CommandResult<()> {
        let mut inner = self.lock();
        if let Some(active) = inner.active_operation.as_mut()
            && active.kind == WatchOperationKind::Sync
            && let Some(sender) = active.cancel.take()
        {
            let _ = sender.send(());
        }
        Ok(())
    }

    /// Releases the sync ownership marker after a run.
    pub fn finish_sync(&self) {
        self.finish_operation(WatchOperationKind::Sync);
    }

    pub(super) fn finish_operation(&self, kind: WatchOperationKind) {
        let mut inner = self.lock();
        if inner
            .active_operation
            .as_ref()
            .is_some_and(|active| active.kind == kind)
        {
            inner.active_operation = None;
        }
    }
}

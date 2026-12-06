//! Trace helpers for watch-initiated `37/01` DataSync config requests.

use huabridge_proto::codec::device as device_codec;
use huabridge_proto::crypto::envelope::is_encrypted_envelope;
use huabridge_proto::message::Message;
use huabridge_proto::trace;

use super::plain::Channel;

/// The key that makes two watch `37/01` requests "identical".
///
/// The Fit 4 repeats one request three times; the trace line's `copy` counts those retries. The
/// key keeps the package names, each item's config id and action and the data length: enough to
/// separate two different requests, and no data bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
struct DataSyncRequestKey {
    source: String,
    destination: String,
    items: Vec<(Option<i32>, Option<u8>, usize)>,
}

/// One distinct request and how often it arrived on this connection.
#[derive(Debug, Clone)]
pub(super) struct DataSyncRequestCount {
    key: DataSyncRequestKey,
    pub(super) count: u32,
}

impl DataSyncRequestCount {
    /// The key of a decoded request.
    fn of(config: &device_codec::DataSyncConfig) -> DataSyncRequestKey {
        DataSyncRequestKey {
            source: config.source.clone(),
            destination: config.destination.clone(),
            items: config
                .items
                .iter()
                .map(|item| (item.config_id, item.action, item.data_len))
                .collect(),
        }
    }
}

impl Channel {
    /// Decodes and traces a watch-initiated `37/01` DataSync config request.
    ///
    /// The trace is read-only: one debug line per item with the masked packages, config id,
    /// action, data length and copy count. The host never answers this push.
    pub(super) fn trace_datasync_config(&mut self, message: &Message) {
        if message.service != device_codec::DATASYNC_SERVICE
            || message.command != device_codec::DATASYNC_CONFIG_COMMAND
        {
            return;
        }
        let Some(envelope) = self.envelope.clone() else {
            return;
        };
        let payload = if is_encrypted_envelope(&message.payload) {
            match envelope.open(&message.payload) {
                Ok(payload) => payload,
                Err(error) => {
                    // An undecryptable push is dropped and logged, never fatal. This is the
                    // `37/01` the watch sends before the host has a key the watch agrees with
                    // (2026-11-23).
                    tracing::debug!(
                        service = message.service,
                        command = message.command,
                        %error,
                        "skipped an undecryptable push"
                    );
                    return;
                }
            }
        } else {
            message.payload.clone()
        };
        let Ok(config) = device_codec::parse_datasync_config(&payload) else {
            return;
        };
        let copy = self.count_datasync_request(&config);
        if trace::enabled() {
            for line in config.trace_lines(copy) {
                tracing::debug!("{line}");
            }
        }
    }

    /// Counts this copy of an identical request on the connection.
    fn count_datasync_request(&mut self, config: &device_codec::DataSyncConfig) -> u32 {
        let key = DataSyncRequestCount::of(config);
        if let Some(entry) = self
            .datasync_requests
            .iter_mut()
            .find(|entry| entry.key == key)
        {
            entry.count = entry.count.saturating_add(1);
            return entry.count;
        }
        self.datasync_requests
            .push(DataSyncRequestCount { key, count: 1 });
        1
    }
}

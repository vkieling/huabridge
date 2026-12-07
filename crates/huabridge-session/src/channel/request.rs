//! One outgoing plaintext request.

use tokio::time::Instant;

use super::ResponseMatcher;

/// One outgoing request.
///
#[derive(Clone)]
pub struct Request<'a> {
    pub(super) service: u8,
    pub(super) command: u8,
    pub(super) payload: &'a [u8],
    pub(super) correlation_id: Option<&'a [u8]>,
    pub(super) matcher: Option<&'a dyn ResponseMatcher>,
    pub(super) overall_deadline: Option<Instant>,
    pub(super) ignore_unsolicited: bool,
    pub(super) timeout: Option<std::time::Duration>,
}

impl<'a> Request<'a> {
    /// A request that expects `service`/`command` as its reply.
    #[must_use]
    pub fn new(service: u8, command: u8, payload: &'a [u8]) -> Self {
        Self {
            service,
            command,
            payload,
            correlation_id: None,
            matcher: None,
            overall_deadline: None,
            ignore_unsolicited: false,
            timeout: None,
        }
    }

    /// Adds the correlation bytes that make a repeated command key unique.
    #[must_use]
    pub fn with_correlation(mut self, correlation_id: &'a [u8]) -> Self {
        self.correlation_id = Some(correlation_id);
        self
    }

    /// Adds a response matcher.
    #[must_use]
    pub fn with_matcher(mut self, matcher: &'a dyn ResponseMatcher) -> Self {
        self.matcher = Some(matcher);
        self
    }

    /// Caps the request at an overall deadline.
    #[must_use]
    pub fn with_deadline(mut self, deadline: Instant) -> Self {
        self.overall_deadline = Some(deadline);
        self
    }

    /// Replaces the channel's per-request timeout for this request only, e.g. a step that waits
    /// for the user to confirm on the watch. The overall deadline still applies.
    #[must_use]
    pub fn with_timeout(mut self, timeout: std::time::Duration) -> Self {
        self.timeout = Some(timeout);
        self
    }

    /// Skips every unsolicited message while waiting, not only the always-ignorable two.
    ///
    #[must_use]
    pub fn ignore_unsolicited(mut self) -> Self {
        self.ignore_unsolicited = true;
        self
    }
}

impl std::fmt::Debug for Request<'_> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Request")
            .field("service", &self.service)
            .field("command", &self.command)
            .field("payload_len", &self.payload.len())
            .field("correlation", &self.correlation_id.is_some())
            .field("matcher", &self.matcher.is_some())
            .field("ignore_unsolicited", &self.ignore_unsolicited)
            .finish()
    }
}

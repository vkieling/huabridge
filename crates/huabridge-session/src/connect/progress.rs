//! Connection stages and the progress events the CLI and the desktop app receive.

/// A successful stage, named after the pairing stage it completes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ConnectStage {
    /// `01/01` link parameters.
    LinkParameters,
    /// `01/16` device status.
    DeviceStatus,
    /// `01/33` security negotiation.
    Negotiation,
    /// The B2 authentication state machine.
    Authenticating,
    /// Encrypted capability discovery.
    Capabilities,
    /// `1a/05` account submission.
    AccountSubmission,
}

impl std::fmt::Display for ConnectStage {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.as_str())
    }
}

impl ConnectStage {
    /// The Swift stage name, used by the CLI's progress lines.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::LinkParameters => "linkParameters",
            Self::DeviceStatus => "deviceStatus",
            Self::Negotiation => "negotiation",
            Self::Authenticating => "authenticating",
            Self::Capabilities => "capabilities",
            Self::AccountSubmission => "accountSubmitted",
        }
    }

    /// True for the stages that run before the watch has accepted an authenticated session.
    ///
    /// Capability discovery and the account submission need the transaction key, so a failure
    /// there proves the watch answered and authenticated.
    #[must_use]
    pub const fn is_before_session(self) -> bool {
        matches!(
            self,
            Self::LinkParameters | Self::DeviceStatus | Self::Negotiation | Self::Authenticating
        )
    }
}

/// One structured progress event for the CLI and the desktop app.
///
/// Reasons never carry key material: they are the [`ConnectError`](super::ConnectError)
/// descriptions, which do not either.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProgressEvent {
    /// A stage started.
    Started(ConnectStage),
    /// A stage finished.
    Finished(ConnectStage),
    /// A stage failed; the session is unusable.
    Failed {
        /// Stage that failed.
        stage: ConnectStage,
        /// Redacted explanation.
        reason: String,
    },
}

/// Receives progress events.
///
pub trait ProgressSink: Send {
    /// Records one event.
    fn event(&mut self, event: ProgressEvent);
}

/// A sink that discards every event.
#[derive(Debug, Clone, Copy, Default)]
pub struct NullProgress;

impl ProgressSink for NullProgress {
    fn event(&mut self, _event: ProgressEvent) {}
}

impl ProgressSink for Vec<ProgressEvent> {
    fn event(&mut self, event: ProgressEvent) {
        self.push(event);
    }
}

pub(super) fn emit(progress: &mut Option<&mut dyn ProgressSink>, event: ProgressEvent) {
    if let Some(sink) = progress.as_deref_mut() {
        sink.event(event);
    }
}

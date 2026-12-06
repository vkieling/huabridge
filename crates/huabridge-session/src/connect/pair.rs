//! Confirmed pairing and recovery from a stale pairing.

use std::future::Future;
use std::time::Duration;

use huabridge_proto::auth::hichain_classic::ClassicError;
use huabridge_transport::{DynTransport, TransportError};

use crate::account::Account;
use crate::credentials::{CredentialLifecycle, CredentialStore};

use super::error::{AuthError, ConnectError};
use super::progress::ProgressSink;
use super::{AuthenticatedSession, SessionIntent};

/// Time to let macOS tear down a failed RFCOMM channel before `pair` opens a new one.
///
/// Same 1.5 s the fetcher waits between area connections against the real Fit 4. The failed
/// channel is closed explicitly first; the pause covers the helper/IOBluetooth teardown that
/// happens after that.
pub const PAIR_RECOVERY_PAUSE: Duration = Duration::from_millis(1500);

/// One boxed connect attempt over a freshly opened link.
pub type PairAttemptFuture<'p> =
    std::pin::Pin<Box<dyn Future<Output = Result<AuthenticatedSession, ConnectError>> + Send + 'p>>;

/// Boxes one attempt so [`pair_recovering`] can call it twice with different sink borrows.
pub fn boxed_pair_attempt<'p, F>(future: F) -> PairAttemptFuture<'p>
where
    F: Future<Output = Result<AuthenticatedSession, ConnectError>> + Send + 'p,
{
    Box::pin(future)
}

/// Runs one confirmed `pair` over a freshly opened link.
///
/// Implemented by the CLI and the desktop app so [`pair_recovering`] can call the same connect
/// sequence twice without owning their borrowed [`ConnectOptions`](super::ConnectOptions) fields.
pub trait PairConnect {
    /// Connects, authenticates and discovers capabilities over `transport`.
    ///
    /// The returned future borrows `self` and `progress` for the attempt only.
    fn connect<'a>(
        &'a mut self,
        transport: DynTransport,
        progress: &'a mut dyn ProgressSink,
    ) -> PairAttemptFuture<'a>;

    /// How long to wait after a rejected credential before opening the next link.
    ///
    /// The live callers return [`PAIR_RECOVERY_PAUSE`]; the simulator and tests keep zero.
    fn recovery_pause(&self) -> Duration {
        Duration::ZERO
    }
}

/// Pairs once, recovering from a watch that no longer accepts the stored credential.
///
/// The first attempt runs the normal confirmed `pair`. Only when it fails with one of the two
/// classic HiChain stale-pairing signatures ([`is_stale_pairing_rejection`]) **and** a verified
/// credential is still stored does this back up the store, retire the verified and pending records
/// for this watch, close the failed link (by dropping its transport) and open one fresh transport
/// for a first bind. A second failure is returned as-is; there is never a third attempt. The backup
/// stays either way.
///
/// The caller owns both link creation and option building, because `ConnectOptions` borrows the
/// progress sink for the lifetime of one attempt; boxing the attempt keeps those borrows out of
/// this signature. `open` is called at most twice. `attempt` must build a confirmed `pair` with
/// the given progress sink. `announce` receives the one user-facing recovery sentence before
/// anything is backed up or deleted. [`PairConnect::recovery_pause`] waits between the closed
/// failed link and the next open; the live implementations return [`PAIR_RECOVERY_PAUSE`], the
/// simulator and tests keep zero.
///
/// # Errors
///
/// The transport failure from `open`, the connect failure, or a backup failure. A backup failure
/// leaves every credential record in place.
pub async fn pair_recovering<F, Fut, A>(
    mut open: F,
    store: &dyn CredentialStore,
    account: &Account,
    device_address: Option<&str>,
    progress: &mut dyn ProgressSink,
    attempt: &mut A,
    announce: &mut (dyn FnMut(&str) + Send),
) -> Result<AuthenticatedSession, ConnectError>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = Result<DynTransport, TransportError>>,
    A: PairConnect,
{
    let first_error = match attempt.connect(open().await?, &mut *progress).await {
        Ok(session) => return Ok(session),
        Err(error) => error,
    };
    if !is_stale_pairing_rejection(&first_error) {
        return Err(first_error);
    }
    let lifecycle = CredentialLifecycle::new(store);
    if !matches!(
        lifecycle.verified_credential(account.id(), device_address),
        Ok(Some(_))
    ) {
        return Err(first_error);
    }

    announce(
        "The watch no longer accepts the stored pairing; backing up the old record and pairing \
         again. Accept the pairing confirmation on the watch; decline any reset/restore prompt.",
    );
    if let Err(error) = store.backup("stale") {
        return Err(ConnectError::Credential(error.into()));
    }
    lifecycle.retire_verified(device_address)?;

    // The connect error path closed the failed channel before returning; give macOS and the
    // helper time to finish tearing the RFCOMM link down before opening the next one.
    let pause = attempt.recovery_pause();
    if !pause.is_zero() {
        tokio::time::sleep(pause).await;
    }
    attempt.connect(open().await?, &mut *progress).await
}

/// True for the classic HiChain signatures a watch with a forgotten token produces.
///
/// Two signatures are known, both with a verified credential stored for this watch:
///
/// - [`ClassicError::PeerProofRejected`], a later op-2 step (the 2026-11-22 stale pairing);
/// - [`ClassicError::PeerRefused`] at step 1 (the 2026-11-23 stale pairing: after Huawei Health on
///   the phone reconnected, the Fit 4 refused the first op-2 step with `errorCode` `-1`).
///
/// The step-1 rule is narrow because a verified credential always selects `Reconnect`, i.e. op 2;
/// an op-1 first bind has no verified credential and is excluded by the credential check the
/// callers apply before treating a rejection as stale.
fn is_stale_pairing_rejection(error: &ConnectError) -> bool {
    matches!(
        error,
        ConnectError::Authentication(AuthError::Classic(ClassicError::PeerProofRejected))
            | ConnectError::Authentication(AuthError::Classic(ClassicError::PeerRefused {
                step: 1,
                ..
            }))
    )
}

/// Maps a verified credential the watch rejected to [`ConnectError::StoredCredentialRejected`].
///
/// All three conditions must hold: the run did not ask for `pair`, a verified (persistent)
/// credential is still stored for this watch, and the failure is one of the classic HiChain
/// stale-pairing signatures ([`is_stale_pairing_rejection`]). Timeouts, transport errors, other
/// auth errors and a pending-only credential keep their own variant.
pub(super) fn stored_credential_rejection(
    intent: SessionIntent,
    store: &dyn CredentialStore,
    account: &Account,
    device_address: Option<&str>,
    error: ConnectError,
) -> ConnectError {
    if matches!(intent, SessionIntent::Pair(_)) {
        return error;
    }
    if !is_stale_pairing_rejection(&error) {
        return error;
    }
    let lifecycle = CredentialLifecycle::new(store);
    match lifecycle.verified_credential(account.id(), device_address) {
        Ok(Some(_)) => ConnectError::StoredCredentialRejected {
            stage: error.stage(),
        },
        _ => error,
    }
}

#[cfg(test)]
mod stale_pairing_tests {
    use std::collections::HashMap;
    use std::sync::Mutex;

    use super::*;
    use crate::connect::{BindConsent, ConnectOptions, ConnectStage};
    use crate::credentials::{CredentialError, PromotionEvidence};
    use huabridge_proto::auth::path::{AuthPath, AuthenticationMode};
    use huabridge_proto::crypto::primitives::AuthToken;
    use huabridge_proto::policy::Area;

    const ACCOUNT: &str = "12345678901234567890";
    const ADDRESS: &str = "AA:BB:CC:DD:EE:FF";

    /// Minimal in-memory store: the classifiers only read the credential slots.
    type RecordKey = (String, Option<String>);

    #[derive(Default)]
    struct Records(Mutex<HashMap<RecordKey, Vec<u8>>>);

    impl CredentialStore for Records {
        fn read(
            &self,
            slot: crate::credentials::CredentialSlot,
            device_address: Option<&str>,
        ) -> Result<Option<Vec<u8>>, CredentialError> {
            Ok(self
                .0
                .lock()
                .expect("records")
                .get(&(slot.as_str().to_owned(), device_address.map(str::to_owned)))
                .cloned())
        }

        fn write(
            &self,
            slot: crate::credentials::CredentialSlot,
            device_address: Option<&str>,
            value: &[u8],
        ) -> Result<(), CredentialError> {
            self.0.lock().expect("records").insert(
                (slot.as_str().to_owned(), device_address.map(str::to_owned)),
                value.to_vec(),
            );
            Ok(())
        }

        fn delete(
            &self,
            slot: crate::credentials::CredentialSlot,
            device_address: Option<&str>,
        ) -> Result<(), CredentialError> {
            self.0
                .lock()
                .expect("records")
                .remove(&(slot.as_str().to_owned(), device_address.map(str::to_owned)));
            Ok(())
        }

        fn backup(&self, _label: &str) -> Result<Option<String>, CredentialError> {
            Ok(None)
        }
    }

    fn fit4_mode() -> AuthenticationMode {
        AuthenticationMode {
            path: AuthPath::HiChain,
            support_type: 4,
            authentication_mode: 4,
        }
    }

    /// A store with a verified classic HiChain credential for `ADDRESS`.
    fn verified_store() -> Records {
        let store = Records::default();
        let lifecycle = CredentialLifecycle::new(&store);
        lifecycle
            .begin_registration(
                &AuthToken::new(vec![0x11; 32]),
                ACCOUNT,
                Some(ADDRESS),
                Some(&fit4_mode()),
            )
            .expect("register");
        lifecycle
            .promote_pending(
                ACCOUNT,
                Some(ADDRESS),
                PromotionEvidence::ClassicHiChainBindProofsVerified,
            )
            .expect("promote");
        store
    }

    fn account() -> Account {
        Account::new(ACCOUNT).expect("valid account")
    }

    fn refused(step: u8) -> ConnectError {
        ConnectError::Authentication(AuthError::Classic(ClassicError::PeerRefused {
            step,
            code: -1,
            reason: None,
        }))
    }

    #[test]
    fn a_step_one_refusal_with_a_verified_credential_is_stale() {
        let store = verified_store();
        let error = stored_credential_rejection(
            SessionIntent::Fetch(Area::Capabilities),
            &store,
            &account(),
            Some(ADDRESS),
            refused(1),
        );
        assert_eq!(
            error,
            ConnectError::StoredCredentialRejected {
                stage: ConnectStage::Authenticating
            }
        );
        assert!(is_stale_pairing_rejection(&refused(1)));
        assert!(is_stale_pairing_rejection(&ConnectError::Authentication(
            AuthError::Classic(ClassicError::PeerProofRejected)
        )));
    }

    #[test]
    fn a_later_step_refusal_is_never_stale() {
        assert!(!is_stale_pairing_rejection(&refused(2)));
        let store = verified_store();
        let error = stored_credential_rejection(
            SessionIntent::Fetch(Area::Capabilities),
            &store,
            &account(),
            Some(ADDRESS),
            refused(2),
        );
        assert_eq!(error, refused(2), "a later step keeps its own error");
    }

    #[test]
    fn a_step_one_refusal_without_a_verified_credential_is_never_stale() {
        let store = Records::default();
        let error = stored_credential_rejection(
            SessionIntent::Fetch(Area::Capabilities),
            &store,
            &account(),
            Some(ADDRESS),
            refused(1),
        );
        assert_eq!(error, refused(1));
    }

    #[test]
    fn a_pair_attempt_keeps_its_own_error() {
        let store = verified_store();
        let error = stored_credential_rejection(
            SessionIntent::Pair(BindConsent::Confirmed),
            &store,
            &account(),
            Some(ADDRESS),
            refused(1),
        );
        assert_eq!(error, refused(1));
    }

    #[test]
    fn the_connection_defaults_submit_the_account() {
        let options = ConnectOptions::new(
            SessionIntent::Fetch(Area::Capabilities),
            &crate::clock::SystemClock,
        );
        assert!(options.submit_account);
    }
}

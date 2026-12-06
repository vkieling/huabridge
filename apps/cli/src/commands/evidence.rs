use std::path::PathBuf;
use std::process::ExitCode;

use chrono::Utc;

use huabridge_proto::policy::Area;
use huabridge_session::connect::SessionIntent;
use huabridge_session::credentials::CredentialLifecycle;
use huabridge_session::fetch::{FetchWindow, SessionOpener};

use crate::backend::Backend;
use crate::output::{CliError, emit};

use super::util::{
    DEFAULT_MAX_RECORDS, check_sim_policy, credential_required, parse_date, resolve_account,
};

/// Options of one `diagnose --evidence` run.
#[derive(Debug, Clone)]
pub struct EvidenceArgs {
    /// Bundle directory; created with mode 0700.
    pub directory: PathBuf,
    /// Write verbatim files to `<directory>/raw` (mode 0600, directory 0700).
    pub keep_raw: bool,
    /// `--since`; defaults to 30 days before `--until`.
    pub since: Option<String>,
    /// `--until`; defaults to now.
    pub until: Option<String>,
}

/// Default evidence window: long enough to cover a few nights and the stress file.
const EVIDENCE_DEFAULT_DAYS: i64 = 30;

/// `diagnose --evidence`: one read-only connection that answers the three open gaps.
///
/// It never binds, sends only the `files` area's documented rows plus every connection's account
/// submission, and makes exactly one attempt. The bundle is written even when a sub-read fails, so
/// the failure text is part of the evidence.
///
/// # Errors
///
/// [`CliError::Usage`] for an invalid window, [`CliError::Failure`] for a missing account or
/// credential, an unknown model, a refused connection or a write error.
pub async fn evidence(
    backend: &mut Backend,
    args: &EvidenceArgs,
    json: bool,
) -> Result<ExitCode, CliError> {
    let resolved = resolve_account()?;
    let lifecycle = CredentialLifecycle::new(backend.store());
    match lifecycle.verified_credential(resolved.account.id(), Some(backend.address())) {
        Ok(Some(_)) => {}
        Ok(None) => return Err(credential_required()),
        Err(error) => return Err(CliError::failure(error.to_string())),
    }
    let profile = backend.prepare_session().await?;
    let now = Utc::now();
    let until = parse_date(args.until.as_deref(), now)?.unwrap_or(now);
    let since = parse_date(args.since.as_deref(), now)?
        .unwrap_or_else(|| until - chrono::Duration::days(EVIDENCE_DEFAULT_DAYS));
    let max_records = usize::try_from(DEFAULT_MAX_RECORDS).unwrap_or(usize::MAX);
    let window = FetchWindow::new(since, until, max_records)
        .map_err(|error| CliError::usage(error.to_string()))?;

    // One connection, one attempt. `Files` is the only area whose rows include the three files.
    let mut opener = backend.opener(resolved.account, profile)?;
    let mut session = opener
        .open(Area::Files)
        .await
        .map_err(|error| CliError::failure(error.to_string()))?;
    if session.request_intent() != SessionIntent::Fetch(Area::Files) {
        session.close().await;
        return Err(CliError::failure(
            "the evidence run requires a read-only files session; nothing was written",
        ));
    }
    let outcome = huabridge_session::evidence::collect(&mut session, &window).await;
    session.close().await;
    check_sim_policy(&opener)?;

    let written = crate::evidence::write_bundle(
        &args.directory,
        &outcome.report,
        &outcome.raw_files,
        args.keep_raw,
    )?;
    if json {
        let object = crate::evidence::to_json(&outcome.report)
            .map_err(|error| CliError::failure(error.to_string()))?;
        emit(&object, true, || {});
    } else {
        println!(
            "{}",
            crate::evidence::render_summary(
                &outcome.report,
                &written.directory,
                written.raw_directory.is_some(),
            )
        );
    }
    Ok(ExitCode::SUCCESS)
}

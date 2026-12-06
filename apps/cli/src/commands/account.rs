use serde_json::{Map, Value};

use huabridge_config::env::HUABRIDGE_USER_ID;
use huabridge_session::account::{self as account_source, AccountError};
use huabridge_store::credential_file::FileCredentialStore;

use crate::backend::normalize_address;
use crate::output::{CliError, emit};

/// `credentials status`.
///
/// The file store is the only credential source; there is no Keychain import action.
///
/// # Errors
///
/// [`CliError::Usage`] for an unknown action; [`CliError::Failure`] for a credential-file failure.
pub fn credentials(action: &str, device: Option<&str>, json: bool) -> Result<(), CliError> {
    match action {
        "status" => {
            let store = FileCredentialStore::from_environment().map_err(|error| {
                CliError::failure(format!(
                    "the credential file location is unavailable: {error}"
                ))
            })?;
            let address = device.map(normalize_address);
            let slots = store
                .present_slots(address.as_deref())
                .map_err(|error| CliError::failure(error.to_string()))?;
            let mut result = Map::new();
            result.insert(
                "path".to_owned(),
                Value::String(store.url().display().to_string()),
            );
            result.insert(
                "slots".to_owned(),
                Value::Array(slots.iter().cloned().map(Value::String).collect()),
            );
            result.insert("usesKeychain".to_owned(), Value::Bool(false));
            emit(&result, json, || {
                println!("Credential file: {}", store.url().display());
                if slots.is_empty() {
                    println!("Stored slots: none");
                } else {
                    println!("Stored slots: {}", slots.join(", "));
                }
            });
            Ok(())
        }
        other => Err(CliError::usage(format!(
            "credentials requires status, not {other}"
        ))),
    }
}

/// `account status`: the configured account id, masked.
///
/// A missing key is `configured: false`, exit 0; an invalid key is an
/// error, as in Swift.
///
/// # Errors
///
/// [`CliError::Failure`] when the value is present but invalid.
pub fn account_status(json: bool) -> Result<(), CliError> {
    match account_source::resolve() {
        Ok(resolved) => {
            let masked = resolved.account.masked();
            let source = resolved.source_label();
            let config_file = resolved.kind() == account_source::AccountSourceKind::ConfigFile;
            let mut result = Map::new();
            result.insert("configured".to_owned(), Value::Bool(true));
            result.insert("maskedAccountID".to_owned(), Value::String(masked.clone()));
            result.insert("source".to_owned(), Value::String(source.clone()));
            // The environment and `.env` labels already name their source, so only the new app
            // fallback adds a key; an existing `.env` keeps its byte-identical output.
            if config_file {
                result.insert(
                    "sourceKind".to_owned(),
                    Value::String(resolved.kind().as_str().to_owned()),
                );
            }
            emit(&result, json, || {
                if config_file {
                    println!("Huawei account ID: {masked} (from {source}, the app setting)");
                } else {
                    println!("Huawei account ID: {masked} (from {source})");
                }
            });
            Ok(())
        }
        Err(AccountError::NotConfigured) => {
            let mut result = Map::new();
            result.insert("configured".to_owned(), Value::Bool(false));
            emit(&result, json, || {
                println!("Huawei account ID: not configured (set {HUABRIDGE_USER_ID} in .env)");
            });
            Ok(())
        }
        Err(error) => Err(CliError::failure(error.to_string())),
    }
}

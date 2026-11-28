//! External-link policy for the desktop webview.
//!
//! The main window only ever shows the app's own bundle. A link the user clicks must not navigate
//! that window: the Tauri navigation guard denies every non-app origin and hands an `https` link
//! to the operating system's browser instead. The same rule backs the `open_external_url` command
//! the UI's [`ExternalLink`](apps/desktop/ui/src/components/ExternalLink.tsx) component calls.
//!
//! `http` is deliberately not opened by the guard: the UI only links to `https` pages, and a
//! downgraded link would expose the request in clear text. A scheme such as `file:`, `javascript:`
//! or `asset:` is denied without opening anything.

use tauri::Url;

use crate::error::CommandError;

/// What the webview should do with one navigation attempt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NavigationDecision {
    /// The app's own page; let the webview handle it.
    Allow,
    /// A public `https` page; deny the in-window navigation and open the system browser.
    OpenExternal,
    /// Anything else; deny the navigation and do nothing else.
    Deny,
}

/// Whether `url` belongs to the app's own page.
///
/// The production bundle lives at `tauri://localhost` on macOS (and `tauri.localhost` over
/// http(s) on other platforms). The Vite dev server is accepted only in debug builds, which is the
/// only place `http://localhost:1420` is the app.
#[must_use]
pub fn is_app_origin(url: &Url) -> bool {
    let host = url.host_str();
    match url.scheme() {
        "tauri" => host == Some("localhost"),
        "http" | "https" if host == Some("tauri.localhost") => true,
        "http" | "https" if cfg!(debug_assertions) && host == Some("localhost") => true,
        _ => false,
    }
}

/// Classifies one navigation attempt.
#[must_use]
pub fn navigation_decision(url: &Url) -> NavigationDecision {
    if is_app_origin(url) {
        NavigationDecision::Allow
    } else if url.scheme() == "https" {
        NavigationDecision::OpenExternal
    } else {
        NavigationDecision::Deny
    }
}

/// Validates a URL before it is handed to the operating system.
///
/// # Errors
///
/// [`CommandError::ExternalLink`] for an unparsable URL, a non-HTTPS scheme, a missing host or an
/// embedded username/password.
pub fn validate_external_url(url: &str) -> Result<Url, CommandError> {
    let parsed = Url::parse(url.trim())
        .map_err(|_| CommandError::ExternalLink("That link is not a valid URL.".to_owned()))?;
    if parsed.scheme() != "https" {
        return Err(CommandError::ExternalLink(
            "Only HTTPS links are opened in the browser.".to_owned(),
        ));
    }
    if parsed.host_str().is_none() {
        return Err(CommandError::ExternalLink(
            "That link does not name a web host.".to_owned(),
        ));
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(CommandError::ExternalLink(
            "Remove the username or password from that link.".to_owned(),
        ));
    }
    Ok(parsed)
}

/// Opens a validated URL with the platform's own browser.
///
/// # Errors
///
/// [`CommandError::ExternalLink`] when the opener cannot start, fails, or the platform has no
/// opener in this build.
pub fn open_in_system_browser(url: &Url) -> Result<(), CommandError> {
    open_url(url.as_str())
}

#[cfg(target_os = "macos")]
fn open_url(url: &str) -> Result<(), CommandError> {
    let status = std::process::Command::new("/usr/bin/open")
        .arg(url)
        .status()
        .map_err(|error| {
            CommandError::ExternalLink(format!("The browser could not be opened: {error}"))
        })?;
    if status.success() {
        Ok(())
    } else {
        Err(CommandError::ExternalLink(
            "The browser could not be opened.".to_owned(),
        ))
    }
}

#[cfg(not(target_os = "macos"))]
fn open_url(_url: &str) -> Result<(), CommandError> {
    Err(CommandError::ExternalLink(
        "Opening links is only wired on macOS in this build.".to_owned(),
    ))
}

/// The Tauri plugin that installs the navigation guard on every webview.
#[must_use]
pub fn navigation_guard<R: tauri::Runtime>() -> tauri::plugin::TauriPlugin<R> {
    tauri::plugin::Builder::new("external-links")
        .on_navigation(|_webview, url| match navigation_decision(url) {
            NavigationDecision::Allow => true,
            NavigationDecision::OpenExternal => {
                // The navigation is cancelled either way; a failed opener only means the user
                // sees nothing, never that the app window leaves the bundle.
                let _ = open_in_system_browser(url);
                false
            }
            NavigationDecision::Deny => false,
        })
        .build()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(value: &str) -> Url {
        Url::parse(value).expect("a test URL")
    }

    #[test]
    fn only_the_app_origin_is_allowed_in_the_window() {
        assert!(is_app_origin(&url("tauri://localhost")));
        assert!(is_app_origin(&url("https://tauri.localhost/index.html")));
        if cfg!(debug_assertions) {
            assert!(is_app_origin(&url("http://localhost:1420/")));
        }
        for outside in [
            "https://example.com/",
            "https://tile.openstreetmap.org/1/0/0.png",
            "http://example.com/",
            "file:///Users/example/secret.txt",
            "javascript:alert(1)",
            "asset://localhost/x",
        ] {
            assert!(!is_app_origin(&url(outside)), "allowed {outside}");
        }
    }

    #[test]
    fn external_links_are_handed_to_the_browser_and_other_schemes_are_denied() {
        assert_eq!(
            navigation_decision(&url("tauri://localhost")),
            NavigationDecision::Allow
        );
        assert_eq!(
            navigation_decision(&url("https://www.openstreetmap.org/copyright")),
            NavigationDecision::OpenExternal
        );
        for denied in [
            "http://www.openstreetmap.org/copyright",
            "file:///tmp/example",
            "javascript:alert(1)",
        ] {
            assert_eq!(
                navigation_decision(&url(denied)),
                NavigationDecision::Deny,
                "{denied}"
            );
        }
    }

    #[test]
    fn the_browser_command_accepts_only_plain_https_links() {
        assert_eq!(
            validate_external_url("https://example.com/help")
                .expect("valid")
                .as_str(),
            "https://example.com/help"
        );
        for refused in [
            "http://example.com/help",
            "javascript:alert(1)",
            "file:///tmp/example",
            "https://user:secret@example.com/",
            "https://",
            "not a url",
        ] {
            assert!(
                matches!(
                    validate_external_url(refused),
                    Err(CommandError::ExternalLink(_))
                ),
                "{refused}"
            );
        }
    }
}

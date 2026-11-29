//! A read-only probe for the live Pocket Casts playlist endpoints.
//!
//! It reads the app's saved token through [`ProviderStore`] and calls the same
//! `POST /user/playlist/list` path the panel uses, including the protobuf fallback. It never
//! signs in, changes a playlist, archives an episode or prints a token, e-mail, title, id or
//! publisher URL. The opt-in trace line names only the endpoint, status and top-level key names.
//!
//! ```sh
//! HUABRIDGE_TRACE=1 cargo run -p huabridge-desktop --example pocketcasts-probe
//! ```
//!
//! Run it from a checkout with an existing `~/.config/huabridge/providers/pocketcasts.json`
//! (`HUABRIDGE_PROVIDERS_DIR` points at a throwaway directory for a test account). The output is:
//!
//! ```text
//! playlists: 12
//! manual: 3
//! smart: 9
//! manual-episodes-present: yes
//! ```
//!
//! Nothing is uploaded to the watch, and no watch connection is opened.

// This example is a command-line report: printing the counts is the whole point.
#![expect(clippy::print_stdout, reason = "the probe example prints its findings")]

use huabridge_desktop_lib::providers::pocketcasts::{
    API_BASE, PODCAST_API_BASE, PocketCastsClient,
};
use huabridge_desktop_lib::providers::store::ProviderStore;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt()
        .with_max_level(tracing::Level::DEBUG)
        .init();

    let store = ProviderStore::default_pocketcasts();
    let token = store
        .token()?
        .filter(|token| !token.is_empty())
        .ok_or("no saved Pocket Casts token; sign in through the desktop app first")?;

    let client = PocketCastsClient::new(API_BASE, PODCAST_API_BASE);
    let playlists = client.playlists(&token).await?;

    let manual = playlists.iter().filter(|playlist| playlist.manual).count();
    let smart = playlists.len().saturating_sub(manual);
    let manual_episodes_present = playlists
        .iter()
        .filter(|playlist| playlist.manual)
        .any(|playlist| !playlist.episodes.is_empty() || !playlist.episode_uuids.is_empty());

    println!("playlists: {}", playlists.len());
    println!("manual: {manual}");
    println!("smart: {smart}");
    println!(
        "manual-episodes-present: {}",
        if manual_episodes_present { "yes" } else { "no" }
    );
    Ok(())
}

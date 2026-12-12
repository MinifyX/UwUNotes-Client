//! Updates for the native app: ask the feed, download, check the signature,
//! hand over. Everything that decides what is trusted lives in
//! `uwunotes-update` and is shared with the Tauri app; this file only fetches
//! bytes and starts what that crate approved.
//!
//! Blocking calls: both functions run on GPUI's background executor.

use std::io::Read as _;
use std::path::PathBuf;
use std::time::Duration;

use uwunotes_update::feed::{self, Offer, FEED, RELEASE_KEY};
use uwunotes_update::{Install, RELEASES};

/// A feed is a few kilobytes; a setup or a package well under this.
const FEED_LIMIT: u64 = 1024 * 1024;
const DOWNLOAD_LIMIT: u64 = 512 * 1024 * 1024;

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(15))
        .timeout_read(Duration::from_secs(60))
        .build()
}

fn fetch(url: &str, limit: u64) -> Result<Vec<u8>, String> {
    let response = agent().get(url).call().map_err(|e| format!("{url}: {e}"))?;
    let mut bytes = Vec::new();
    response
        .into_reader()
        .take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("{url}: {e}"))?;
    if bytes.len() as u64 > limit {
        return Err(format!("{url} is larger than an update can be."));
    }
    Ok(bytes)
}

/// How this copy updates. Only a `.deb` copy can tell from outside: dpkg's
/// file list names its executable. The AUR package is the same files under
/// pacman, so dpkg does not list them and it updates with pacman.
fn install_kind() -> Install {
    let exe = std::env::current_exe().ok();
    uwunotes_update::detect(Some(uwunotes_update::Package::Deb), exe.as_deref())
}

/// What the feed offers this copy, if anything.
pub fn check() -> Result<Option<Offer>, String> {
    let key = feed::platform_key(install_kind(), std::env::consts::OS, std::env::consts::ARCH);
    let text = String::from_utf8(fetch(FEED, FEED_LIMIT)?).map_err(|e| e.to_string())?;
    feed::offer(&text, env!("CARGO_PKG_VERSION"), &key)
}

/// Downloads `offer`, checks it against the release key, and starts it. `Ok`
/// means the app has to quit now so the setup or the restart can take over.
pub fn install(offer: &Offer) -> Result<(), String> {
    let install = install_kind();
    let Some(name) =
        uwunotes_update::release_file_name(&offer.version, install, std::env::consts::ARCH)
    else {
        return Err(format!(
            "Diese Kopie aktualisiert sich nicht selbst: {RELEASES}"
        ));
    };
    let bytes = fetch(&offer.entry.url, DOWNLOAD_LIMIT)?;
    if !uwunotes_update::verify(Some(RELEASE_KEY), &bytes, &offer.entry.signature, &name) {
        return Err(format!(
            "{name} ist nicht das, was das Release signiert hat."
        ));
    }
    match install {
        Install::Setup => {
            let file = uwunotes_update::save_setup(&local_data(), &name, &bytes)
                .map_err(|e| e.to_string())?;
            // Checked again on disk, through a handle held until the setup runs.
            let _held = uwunotes_update::read_back_and_verify(
                Some(RELEASE_KEY),
                &file,
                &offer.entry.signature,
                &name,
            )
            .map_err(|e| e.to_string())?;
            uwunotes_update::start_setup(&file).map_err(|e| e.to_string())
        }
        Install::Package(package) => {
            uwunotes_update::install_package(package, &bytes, &name)?;
            let exe = std::env::current_exe().map_err(|e| e.to_string())?;
            std::process::Command::new(exe)
                .spawn()
                .map(drop)
                .map_err(|e| e.to_string())
        }
        Install::ByHand => unreachable!("release_file_name has no name for it"),
    }
}

/// `%LOCALAPPDATA%\UwUNotes`: only Windows copies save a setup.
fn local_data() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("UwUNotes")
}

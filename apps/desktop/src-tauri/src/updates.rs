//! Looking for a newer UwUNotes, and installing one: the two commands, around
//! `tauri-plugin-updater`. Which feed and which key are the plugin's,
//! configured in `tauri.conf.json`; what an update is for this copy, the second
//! signature check on the bytes on disk and the handover to the setup or the
//! package manager are `uwunotes-update`'s, whose documentation tells the
//! whole story.

use std::sync::OnceLock;
use std::time::Duration;

use tauri::async_runtime::Mutex;
use tauri::ipc::Channel;
use tauri::{AppHandle, Manager as _, State};
use tauri_plugin_updater::{Update, UpdaterExt as _};
use uwunotes_fs::FsError;
use uwunotes_update::{
    install_package, read_back_and_verify, release_file_name, save_setup, start_setup, verify,
    DownloadProgress, Install, Package, UpdateCheck, RELEASES,
};

use crate::CommandResult;

/// A check nobody is waiting for any more is a check that should stop. Long
/// enough for a slow tethered connection, short enough that "check now" answers
/// while the user is still looking at the button.
const CHECK_TIMEOUT: Duration = Duration::from_secs(30);

/// How far a download moves before the page hears about it again, when the
/// server sent no `Content-Length` and there is no percentage to step by.
const PROGRESS_STEP: u64 = 512 * 1024;

/// How this copy updates, found out once: none of it changes while it runs.
fn this_copy() -> Install {
    static FOUND: OnceLock<Install> = OnceLock::new();
    *FOUND.get_or_init(|| {
        use tauri::utils::config::BundleType;
        let bundle = match tauri::utils::platform::bundle_type() {
            Some(BundleType::Deb) => Some(Package::Deb),
            Some(BundleType::Rpm) => Some(Package::Rpm),
            _ => None,
        };
        uwunotes_update::detect(bundle, std::env::current_exe().ok().as_deref())
    })
}

/// The update the last check found, waiting for [`install_update`].
///
/// An async mutex rather than a `std` one, because both commands hold it across
/// an `await`: the check while it talks to GitHub, the install while it
/// downloads. Holding it is also what serialises them — a second press of
/// "install" waits for the first instead of fetching the setup twice.
#[derive(Default)]
pub(crate) struct Updates {
    found: Mutex<Option<Update>>,
}

/// Asks the feed whether there is a newer version, and remembers the answer.
#[tauri::command]
pub(crate) async fn check_for_update(
    app: AppHandle,
    state: State<'_, Updates>,
) -> CommandResult<UpdateCheck> {
    let mut found = state.found.lock().await;
    // A fresh check drops the old answer first: offering to install something
    // the feed has since withdrawn is worse than having to check again.
    *found = None;

    let updater = match app.updater_builder().timeout(CHECK_TIMEOUT).build() {
        Ok(updater) => updater,
        Err(error) => return Ok(no_answer("the updater could not be set up", &error)),
    };

    match updater.check().await {
        Ok(Some(update)) => {
            let answer = UpdateCheck::Available {
                version: update.version.clone(),
                notes: update.body.clone(),
                installable: this_copy() != Install::ByHand,
            };
            *found = Some(update);
            Ok(answer)
        }
        Ok(None) => Ok(UpdateCheck::None),
        Err(error) => Ok(no_answer("the update feed could not be read", &error)),
    }
}

/// Downloads the update the last check found and installs it: through its
/// setup on Windows, through the package manager for the Linux packages.
///
/// When it works this does not return: on Windows the setup starts and this
/// process ends, on Linux the package is installed and this process restarts
/// into it. Anything that has to reach the disk first has to be there before
/// the page calls this, because the window's own close guard never runs — see
/// `lib/updates.ts`, which writes the session and its drafts beforehand.
#[tauri::command]
pub(crate) async fn install_update(
    app: AppHandle,
    state: State<'_, Updates>,
    on_progress: Channel<DownloadProgress>,
) -> CommandResult<()> {
    let by_hand = || {
        FsError::other(
            None,
            format!(
                "Updates on this system are installed by hand: download the new version from {RELEASES}."
            ),
        )
    };
    let install = this_copy();
    if install == Install::ByHand {
        return Err(by_hand());
    }
    let found = state.found.lock().await;
    let Some(update) = found.as_ref() else {
        return Err(FsError::other(
            None,
            "Nothing has been found to install; check for an update first.",
        ));
    };
    // The name the release signed this download under, which the check below
    // requires the signature to carry.
    let Some(name) = release_file_name(&update.version, install, std::env::consts::ARCH) else {
        return Err(by_hand());
    };

    let mut received = 0u64;
    let mut reported = 0u64;
    // `download` is where the minisign signature is checked against the public
    // key in `tauri.conf.json`, and there is no other way to the bytes.
    let bytes = update
        .download(
            |chunk, total| {
                received += chunk as u64;
                // One message per chunk is several thousand for one setup, and
                // a bar cannot draw finer than a percent anyway.
                let step = total.map_or(PROGRESS_STEP, |total| (total / 100).max(1));
                let finished = Some(received) == total;
                if !finished && received - reported < step {
                    return;
                }
                reported = received;
                let _ = on_progress.send(DownloadProgress { received, total });
            },
            || {},
        )
        .await
        .map_err(|error| {
            FsError::other(None, format!("The update could not be downloaded: {error}"))
        })?;

    if let Install::Package(package) = install {
        // Checked by the plugin already; checked here again for the name in
        // the signature, which the plugin does not look at.
        if !verify(pubkey(&app).as_deref(), &bytes, &update.signature, &name) {
            return Err(FsError::other(
                None,
                format!("The downloaded {name} is not what the release signed, so it was not installed."),
            ));
        }
        // What the release page calls the file, for the command in an error.
        let asset = update
            .download_url
            .path_segments()
            .and_then(|mut segments| segments.next_back())
            .unwrap_or(name.as_str())
            .to_owned();
        // pkexec waits for a password, so off the async runtime's threads.
        tauri::async_runtime::spawn_blocking(move || install_package(package, &bytes, &asset))
            .await
            .map_err(|error| {
                FsError::other(None, format!("The update could not be installed: {error}"))
            })?
            .map_err(|message| FsError::other(None, message))?;
        tracing::info!(%name, "installed by the package manager, restarting");
        app.restart();
    }

    let local = app.path().app_local_data_dir().map_err(|error| {
        FsError::other(None, format!("There is nowhere to put the update: {error}"))
    })?;
    let file = save_setup(&local, &name, &bytes)?;
    // Checked once by the plugin when it arrived, and again now, on what is
    // actually in that file — through the handle that then keeps anyone from
    // replacing it while the setup is being started.
    let locked = read_back_and_verify(pubkey(&app).as_deref(), &file, &update.signature, &name)?;

    start_setup(&file)?;
    // Only now: until the setup process exists, nothing else may put other
    // bytes under that name.
    drop(locked);

    tracing::info!(version = %update.version, "handing over to the setup");
    app.exit(0);
    Ok(())
}

/// The release key, as `tauri.conf.json` carries it into every installed copy.
fn pubkey(app: &AppHandle) -> Option<String> {
    app.config()
        .plugins
        .0
        .get("updater")
        .and_then(|updater| updater.get("pubkey"))
        .and_then(|key| key.as_str())
        .map(str::to_string)
}

/// Every way a check can come back empty-handed ends here: one log line, and a
/// result the page is free to ignore.
fn no_answer(what: &str, error: &tauri_plugin_updater::Error) -> UpdateCheck {
    tracing::warn!(%error, "{what}");
    UpdateCheck::Failed {
        message: error.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The key that signs the releases, by its minisign id `665FE923BCD2E6A4`.
    /// Spelled out here because the sibling projects have keys of their own in
    /// neighbouring folders, and the wrong one builds, ships, installs and then
    /// refuses every update it is ever offered.
    const RELEASE_KEY: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IDY2NUZFOTIzQkNEMkU2QTQKUldTazV0SzhJK2xmWmphYVBuN3cwNW1xTDRCbHhNb20yOGtBeW10eHlTbUhCTFRaSWdPL21tdnMK";

    fn config() -> serde_json::Value {
        serde_json::from_str(include_str!("../tauri.conf.json")).unwrap()
    }

    /// The feed address and the key are the entire updater. Nothing at build
    /// time notices that either of them is wrong, and nothing at run time does
    /// either — the app simply never updates.
    #[test]
    fn the_config_names_the_feed_and_carries_the_release_key() {
        let config = config();
        let updater = &config["plugins"]["updater"];

        assert_eq!(updater["pubkey"], RELEASE_KEY);
        assert_eq!(
            updater["endpoints"],
            serde_json::json!([
                "https://raw.githubusercontent.com/MinifyX/UwUNotes-Client/updates/latest.json"
            ])
        );
    }

    /// Windows runs the downloaded setup; a Mac never installs anything itself
    /// and is sent to the releases page. On Linux it depends on the package the
    /// binary came in, and a test binary came in none, so it installs by hand.
    #[test]
    fn windows_installs_through_the_setup_and_an_unpackaged_copy_by_hand() {
        if cfg!(windows) {
            assert_eq!(this_copy(), Install::Setup);
        } else {
            assert_eq!(this_copy(), Install::ByHand);
        }
        assert!(RELEASES.starts_with("https://github.com/MinifyX/UwUNotes-Client/"));
    }
}

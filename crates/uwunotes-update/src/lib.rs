//! Looking for a newer UwUNotes, and installing one.
//!
//! Two commands and no schedule of its own: the page asks once shortly after
//! start-up, and again whenever the user presses "check now". Everything that
//! decides *what* an update is — which feed, which public key, whether the
//! signature belongs to the file that was downloaded — is
//! `tauri-plugin-updater`'s, configured in `tauri.conf.json` and never
//! overridden here. That is the whole point of the arrangement: an endpoint the
//! page could set, or a path that runs bytes the updater plugin has not
//! checked, would turn a text editor into a way of handing somebody a program.
//!
//! On Windows the plugin does not install. The artifact is UwUNotes' own
//! setup — the same file people download by hand, published as
//! `UwUNotes-windows-<x64|arm64>-setup.exe` and signed as
//! `UwUNotes-Setup-<version>.exe` (x64) or
//! `UwUNotes-Setup-<version>-windows-arm64.exe` — and installing it means
//! running it, with `--update --wait-pid <this process>`, and then quitting so
//! it can replace an exe nobody has open any more. The plugin stays for the
//! two steps that must not be hand-rolled: asking the feed, and checking what
//! came back against the public key compiled into this binary. Which of the two
//! setups a copy asks for follows from the processor it was built for: the
//! plugin looks up `windows-x86_64` or `windows-aarch64`, and
//! [`release_file_name`] expects the matching name.
//!
//! That signature is checked a second time here, on the bytes lying on disk,
//! immediately before the setup is started. Between the download and the start
//! the file sits in a folder anything running as this user can write to, and a
//! check of bytes other than the ones that run is not a check. It is read back
//! through a handle that refuses everyone else write and delete access, and
//! that handle is held until the setup process exists.
//!
//! The updater handle is built per call rather than kept in the app state.
//! Building one reads the config and does nothing else, and a stored handle
//! would only be a second place where the endpoint lives. What *is* kept is the
//! [`Update`] the last check found, because installing has to use exactly the
//! artifact whose signature was verified, not whatever the feed says a moment
//! later.
//!
//! What this module deliberately does not do: tell anyone that a check failed.
//! No network, a feed that 404s, a feed full of GitHub's HTML error page — all
//! of them are "no update today" and a `warn` line in the log. The distinction
//! between that and a failure worth showing is the page's, and it only shows
//! one when the user pressed a button first. It also does not decide what
//! installing means — where UwUNotes lives, what is replaced, whether the
//! packed version is newer than the installed one. That is the setup's, and it
//! is the setup that refuses to go backwards.
//!
//! **The Linux packages install through their package manager.** A copy that
//! was installed from UwUNotes' `.deb` or `.rpm` knows it (Tauri's bundler
//! marks the binary), and the plugin looks up `linux-<arch>-deb` or
//! `linux-<arch>-rpm` for it. Such a copy downloads the package, checks it
//! here like a setup, and hands it to `pkexec dpkg -i` or
//! `pkexec rpm -U --oldpackage`; then it restarts into the new version. Not
//! through the plugin's own `install`: that runs `rpm -U` without
//! `--oldpackage`, and rpm sorts `0.5.0-beta.2` after `0.5.0`, so an rpm copy
//! on a beta would refuse the finished version for good. That the offered
//! version is newer has been decided by the feed check already, and that it is
//! the one the release signed by [`verify`]. Only when the user pressed
//! "Install and restart", never by itself at start: the password prompt is not
//! something to spring on anybody. Without pkexec or a polkit agent the error
//! says the `sudo dpkg -i` / `sudo rpm -U --oldpackage` line to type instead.
//!
//! And only if the package manager really owns this executable: the AUR
//! package is the `.deb`'s contents repacked, so it carries the same mark, and
//! running dpkg on an Arch system would be wrong in every way. So [`detect`]
//! asks dpkg's own file list, or `rpm -qf`, before it believes the mark.
//!
//! The checked bytes go to a fresh folder only this user can open, and that is
//! the file root installs. Something running as this user that swapped it
//! could as well have started pkexec with a package of its own; the password
//! prompt is the same either way.
//!
//! **Everything else installs by hand**: macOS, the copies the per-user Linux
//! setup of 0.4.x installed, the portable folder, the AUR package. The feed
//! lists them all the same (`darwin-*`, `linux-x86_64`, `linux-aarch64`),
//! because the plugin answers "no such platform" to a copy whose platform the
//! feed does not name — and those copies should hear about a new version as
//! much as any other. But what they would download is a `.tar.gz` or a `.dmg`,
//! not a program to start with `--update`, so there:
//!
//! - the check answers exactly as on Windows, with
//!   `installable: false` in the [`UpdateCheck::Available`] it sends — the
//!   page's cue to show the version and a link to the releases page instead of
//!   "Install and restart";
//! - installing downloads nothing and returns an `FsError` of kind
//!   `other` whose message names [`RELEASES`], for a page that calls it anyway.
//!
//! Which of the three a copy is gets decided at run time, not by `cfg`, so
//! every path below compiles — and is linted and tested — on every system.

pub mod feed;

use std::fs::File;
use std::io::Read as _;
use std::path::{Path, PathBuf};

use base64::Engine as _;
use serde::Serialize;
use uwunotes_fs::{FsError, FsResult};

/// Where a downloaded setup waits, under the app's own local data folder.
const UPDATES_FOLDER: &str = "updates";

/// Where an update comes from on a system where the editor cannot install it
/// itself.
pub const RELEASES: &str = "https://github.com/MinifyX/UwUNotes-Client/releases/latest";

/// What the `.deb` and the `.rpm` call the package, and what dpkg names its
/// file list after.
pub const PACKAGE: &str = "uwunotes";

/// dpkg's record of the files the `uwunotes` package installed.
const DPKG_LIST: &str = "/var/lib/dpkg/info/uwunotes.list";

/// How this copy of the editor gets a newer version of itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Install {
    /// Runs the downloaded setup with `--update`: every Windows copy.
    Setup,
    /// Hands the downloaded package to the package manager that owns this copy.
    Package(Package),
    /// Says there is an update and links [`RELEASES`].
    ByHand,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Package {
    Deb,
    Rpm,
}

/// Whether dpkg installed this executable as part of `uwunotes`. No list, no
/// package: an Arch system with the AUR package has no dpkg database at all.
pub fn dpkg_owns(exe: &Path) -> bool {
    std::fs::read_to_string(DPKG_LIST).is_ok_and(|list| lists(&list, exe))
}

/// dpkg's `.list` files are one absolute path per line.
pub fn lists(list: &str, exe: &Path) -> bool {
    list.lines().any(|line| Path::new(line.trim()) == exe)
}

/// Whether rpm's database says `uwunotes` owns this executable.
pub fn rpm_owns(exe: &Path) -> bool {
    std::process::Command::new("rpm")
        .args(["-qf", "--queryformat", "%{NAME}\\n"])
        .arg(exe)
        .output()
        .is_ok_and(|out| {
            out.status.success() && names_package(&String::from_utf8_lossy(&out.stdout))
        })
}

/// `rpm -qf` prints the owning package's name, one line per owner.
pub fn names_package(output: &str) -> bool {
    output.lines().any(|line| line.trim() == PACKAGE)
}

/// How a copy that came in this package (as the bundler marked it) updates:
/// through the package manager only if it really owns `exe`, since the AUR
/// package is the `.deb` repacked and carries the same mark. Windows always
/// runs the setup; everything else installs by hand.
pub fn detect(bundle: Option<Package>, exe: Option<&Path>) -> Install {
    if cfg!(windows) {
        return Install::Setup;
    }
    if !cfg!(target_os = "linux") {
        return Install::ByHand;
    }
    match (bundle, exe) {
        (Some(Package::Deb), Some(exe)) if dpkg_owns(exe) => Install::Package(Package::Deb),
        (Some(Package::Rpm), Some(exe)) if rpm_owns(exe) => Install::Package(Package::Rpm),
        _ => Install::ByHand,
    }
}

/// What a check found.
///
/// Note the missing fourth possibility: this never comes back as an `Err`. A
/// feed that could not be read is a [`UpdateCheck::Failed`], which the start-up
/// check treats exactly like [`UpdateCheck::None`]. The variant exists so that
/// a check the user asked for can say it got no answer, rather than claiming
/// the editor is up to date when nothing was ever reached.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "status", rename_all = "camelCase")]
pub enum UpdateCheck {
    None,
    Available {
        version: String,
        /// The release notes out of the feed. Text written elsewhere, so the
        /// page renders it as text and never as markup.
        notes: Option<String>,
        /// Whether "Install and restart" can work here: `true` on Windows and
        /// for the Linux packages, `false` everywhere else, where the update
        /// is a download from [`RELEASES`] instead.
        installable: bool,
    },
    Failed {
        message: String,
    },
}

/// How far the download has got, for the bar in the hint.
#[derive(Debug, Clone, Serialize)]
pub struct DownloadProgress {
    pub received: u64,
    /// `null` when the server sent no `Content-Length`. The page has to draw
    /// something honest for that case rather than invent a percentage.
    pub total: Option<u64>,
}

/// The name the release signs the update for this copy under — which the
/// signature has to carry, or the download is refused. `None` for a copy that
/// installs by hand.
///
/// The two Windows names and the ones before them are compiled into every copy
/// out there, so they never change: the release publishes the file under a
/// stable name of its own and signs it under this one (scripts/release-files.mjs).
pub fn release_file_name(version: &str, install: Install, arch: &str) -> Option<String> {
    match (install, arch) {
        (Install::Setup, "x86_64") => Some(format!("UwUNotes-Setup-{version}.exe")),
        (Install::Setup, "aarch64") => Some(format!("UwUNotes-Setup-{version}-windows-arm64.exe")),
        (Install::Package(Package::Deb), "x86_64" | "aarch64") => {
            Some(format!("UwUNotes-{version}-linux-{arch}.deb"))
        }
        (Install::Package(Package::Rpm), "x86_64" | "aarch64") => {
            Some(format!("UwUNotes-{version}-linux-{arch}.rpm"))
        }
        _ => None,
    }
}

/// What installs a package over the one that is there. `--oldpackage`
/// because rpm sorts `0.5.0-beta.2` after `0.5.0`; whether the offered
/// version is newer was decided by the feed check, not by rpm.
pub fn package_command(package: Package) -> (&'static str, &'static [&'static str]) {
    match package {
        Package::Deb => ("deb", &["dpkg", "-i"]),
        Package::Rpm => ("rpm", &["rpm", "-U", "--oldpackage"]),
    }
}

/// The same, for a person to type when pkexec cannot ask for the password.
pub fn manual_command(package: Package, asset: &str) -> String {
    let (_, command) = package_command(package);
    format!("sudo {} {asset}", command.join(" "))
}

/// Installs a checked `.deb` or `.rpm` through its package manager, which asks
/// for the administrator password through pkexec. Blocks until it is done.
///
/// The bytes go to a fresh folder only this user can open, and root installs
/// that file: nothing else is lying around under a name that could be swapped
/// between the check and the install.
pub fn install_package(package: Package, bytes: &[u8], asset: &str) -> Result<(), String> {
    let by_hand = || {
        format!(
            "Download {asset} from {RELEASES} and install it with `{}`.",
            manual_command(package, asset)
        )
    };
    let failed = |error: std::io::Error| format!("The update could not be installed: {error}");
    let (extension, command) = package_command(package);
    let staging = tempfile::Builder::new()
        .prefix("uwunotes-update-")
        .tempdir()
        .map_err(failed)?;
    let file = staging.path().join(format!("{PACKAGE}.{extension}"));
    std::fs::write(&file, bytes).map_err(failed)?;

    let status = std::process::Command::new("pkexec")
        .args(command)
        .arg(&file)
        .stdin(std::process::Stdio::null())
        .status()
        .map_err(|error| {
            format!(
                "There is no pkexec to ask for the administrator password ({error}). {}",
                by_hand()
            )
        })?;
    match status.code() {
        Some(0) => Ok(()),
        // pkexec's own: the password dialog was closed, or there is no polkit
        // agent to show one.
        Some(126) => Err("The password was not given, so nothing was installed.".to_owned()),
        Some(127) => Err(format!(
            "The administrator password could not be asked for (polkit). {}",
            by_hand()
        )),
        _ => Err(format!(
            "The package manager did not install the update ({status}). {}",
            by_hand()
        )),
    }
}

/// How the setup is told this is an update and whose exit it has to wait for.
///
/// `--wait-pid` is the whole handover: the setup waits for this process to be
/// gone before it replaces the file this process is running from.
pub fn handover_args(pid: u32) -> [String; 3] {
    [
        "--update".to_owned(),
        "--wait-pid".to_owned(),
        pid.to_string(),
    ]
}

/// Writes the downloaded setup into a folder of the app's own, emptied first.
///
/// Emptied because a refused or interrupted update otherwise leaves a setup
/// behind, and the only file that should be in there is the one this download
/// just checked. It is a folder the user can write to — and so can anything
/// else running as the user, which is why [`read_back_and_verify`] exists.
pub fn save_setup(local_data_dir: &Path, name: &str, bytes: &[u8]) -> FsResult<PathBuf> {
    let dir = local_data_dir.join(UPDATES_FOLDER);
    let _ = std::fs::remove_dir_all(&dir);

    let failed = |error: std::io::Error| {
        FsError::other(None, format!("The update could not be saved: {error}"))
    };
    std::fs::create_dir_all(&dir).map_err(failed)?;
    let file = dir.join(name);
    std::fs::write(&file, bytes).map_err(failed)?;
    Ok(file)
}

/// Reads the saved setup back, checks its signature, and returns the handle it
/// was read through — which holds the file until the caller drops it.
///
/// A setup that does not verify is deleted rather than left lying around under
/// the name a release published. The delete waits until the handle is gone,
/// because the lock it holds is precisely a refusal to let anyone delete it.
pub fn read_back_and_verify(
    pubkey: Option<&str>,
    file: &Path,
    signature: &str,
    name: &str,
) -> FsResult<File> {
    let checked = locked_and_checked(pubkey, file, signature, name);
    if checked.is_err() {
        let _ = std::fs::remove_file(file);
    }
    checked
}

fn locked_and_checked(
    pubkey: Option<&str>,
    file: &Path,
    signature: &str,
    name: &str,
) -> FsResult<File> {
    let unreadable =
        |error: std::io::Error| FsError::other(None, format!("The update was not saved: {error}"));

    let mut handle = open_locked(file).map_err(unreadable)?;
    let mut bytes = Vec::new();
    handle.read_to_end(&mut bytes).map_err(unreadable)?;

    if !verify(pubkey, &bytes, signature, name) {
        return Err(FsError::other(
            None,
            format!("The downloaded {name} is not what the release signed, so it was not started."),
        ));
    }
    Ok(handle)
}

/// Opens a file for reading while refusing everyone else write and delete
/// access. Starting it as a program still works: that only needs reading.
pub fn open_locked(path: &Path) -> std::io::Result<File> {
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt as _;
        const FILE_SHARE_READ: u32 = 0x1;
        options.share_mode(FILE_SHARE_READ);
    }
    options.open(path)
}

/// Starts the setup, which waits for this process to end and then replaces it.
pub fn start_setup(file: &Path) -> FsResult<()> {
    std::process::Command::new(file)
        .args(handover_args(std::process::id()))
        .spawn()
        .map(|_| ())
        .map_err(|error| FsError::other(None, format!("The update could not be started: {error}")))
}

/// Both the key and the signature come base64-wrapped, the way Tauri's signer
/// writes them. The feed itself is not signed, only the setup is; the
/// signature's trusted comment names the file that was signed, so checking it
/// ties the version the feed claims to the version somebody actually signed.
pub fn verify_with(pubkey: &str, bytes: &[u8], signature: &str, file_name: &str) -> bool {
    let decode = |text: &str| {
        base64::engine::general_purpose::STANDARD
            .decode(text.trim())
            .ok()
            .and_then(|raw| String::from_utf8(raw).ok())
    };
    let (Some(pubkey), Some(signature)) = (decode(pubkey), decode(signature)) else {
        return false;
    };
    let (Ok(key), Ok(signature)) = (
        minisign_verify::PublicKey::decode(&pubkey),
        minisign_verify::Signature::decode(&signature),
    ) else {
        return false;
    };
    key.verify(bytes, &signature, false).is_ok()
        && signs_file(signature.trusted_comment(), file_name)
}

/// Tauri's signer writes `timestamp:<secs>\tfile:<name>` as the trusted comment.
pub fn signs_file(trusted_comment: &str, file_name: &str) -> bool {
    trusted_comment
        .split('\t')
        .filter_map(|part| part.trim().strip_prefix("file:"))
        .any(|name| name == file_name)
}

/// Checks a download against the release key. No key, no update — never the
/// other way round.
pub fn verify(pubkey: Option<&str>, bytes: &[u8], signature: &str, file_name: &str) -> bool {
    pubkey.is_some_and(|key| verify_with(key, bytes, signature, file_name))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The key that signs the releases, by its minisign id `665FE923BCD2E6A4`.
    /// Spelled out here because the sibling projects have keys of their own in
    /// neighbouring folders, and the wrong one builds, ships, installs and then
    /// refuses every update it is ever offered.
    const RELEASE_KEY: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IDY2NUZFOTIzQkNEMkU2QTQKUldTazV0SzhJK2xmWmphYVBuN3cwNW1xTDRCbHhNb20yOGtBeW10eHlTbUhCTFRaSWdPL21tdnMK";

    /// One name per platform, in three places that never see each other:
    /// `scripts/release-files.mjs` signs under it, `scripts/update-feed.mjs`
    /// checks the signature for it, and this is what the signature is required
    /// to name. The x64 one is what every copy since 0.2.0 expects.
    #[test]
    fn each_copy_expects_the_name_the_release_signs_for_it() {
        let name = |install, arch| release_file_name("0.3.0", install, arch);
        assert_eq!(
            name(Install::Setup, "x86_64").as_deref(),
            Some("UwUNotes-Setup-0.3.0.exe")
        );
        assert_eq!(
            name(Install::Setup, "aarch64").as_deref(),
            Some("UwUNotes-Setup-0.3.0-windows-arm64.exe")
        );
        assert_eq!(
            name(Install::Package(Package::Deb), "x86_64").as_deref(),
            Some("UwUNotes-0.3.0-linux-x86_64.deb")
        );
        assert_eq!(
            name(Install::Package(Package::Deb), "aarch64").as_deref(),
            Some("UwUNotes-0.3.0-linux-aarch64.deb")
        );
        assert_eq!(
            name(Install::Package(Package::Rpm), "x86_64").as_deref(),
            Some("UwUNotes-0.3.0-linux-x86_64.rpm")
        );
        assert_eq!(
            name(Install::Package(Package::Rpm), "aarch64").as_deref(),
            Some("UwUNotes-0.3.0-linux-aarch64.rpm")
        );
        assert_eq!(name(Install::ByHand, "x86_64"), None);
        assert_eq!(name(Install::Setup, "x86"), None);
    }

    /// Only a file list that names this very executable counts as dpkg owning
    /// it — not the list of some other package, not a similar path.
    #[test]
    fn dpkg_owns_only_what_its_list_names() {
        let list =
            "/.\n/usr\n/usr/bin\n/usr/bin/uwunotes\n/usr/share/applications/uwunotes.desktop\n";
        assert!(lists(list, Path::new("/usr/bin/uwunotes")));
        assert!(!lists(list, Path::new("/usr/bin/uwunotes-desktop")));
        assert!(!lists(list, Path::new("/opt/UwUNotes/usr/bin/uwunotes")));
        assert!(!lists("", Path::new("/usr/bin/uwunotes")));
    }

    /// `--oldpackage`, or an rpm copy on a beta never takes the finished
    /// version: rpm sorts `0.5.0-beta.2` after `0.5.0`.
    #[test]
    fn packages_are_installed_over_whatever_version_is_there() {
        assert_eq!(package_command(Package::Deb), ("deb", &["dpkg", "-i"][..]));
        assert_eq!(
            package_command(Package::Rpm),
            ("rpm", &["rpm", "-U", "--oldpackage"][..])
        );
        assert_eq!(
            manual_command(Package::Rpm, "UwUNotes-linux-x64.rpm"),
            "sudo rpm -U --oldpackage UwUNotes-linux-x64.rpm"
        );
        assert_eq!(
            manual_command(Package::Deb, "UwUNotes-linux-arm64.deb"),
            "sudo dpkg -i UwUNotes-linux-arm64.deb"
        );
    }

    #[test]
    fn rpm_owns_only_for_our_package() {
        assert!(names_package("uwunotes\n"));
        assert!(!names_package("uwunotes-bin\n"));
        assert!(!names_package(
            "file /usr/bin/uwunotes is not owned by any package\n"
        ));
    }

    /// The handover, as the setup parses it. Without the pid the setup would
    /// start replacing files under a running editor.
    #[test]
    fn the_setup_is_told_which_process_to_wait_for() {
        assert_eq!(handover_args(4321), ["--update", "--wait-pid", "4321"]);
    }

    /// The page switches on `status`. It and this enum are one contract.
    #[test]
    fn a_check_serialises_the_way_the_page_reads_it() {
        let json = |value: &UpdateCheck| serde_json::to_string(value).unwrap();

        assert_eq!(json(&UpdateCheck::None), r#"{"status":"none"}"#);
        assert_eq!(
            json(&UpdateCheck::Available {
                version: "0.2.0".into(),
                notes: None,
                installable: true,
            }),
            r#"{"status":"available","version":"0.2.0","notes":null,"installable":true}"#
        );
        assert_eq!(
            json(&UpdateCheck::Failed {
                message: "no".into(),
            }),
            r#"{"status":"failed","message":"no"}"#
        );
    }

    /// A real `tauri signer sign` signature, over these eighteen bytes, from a
    /// throwaway key made for this test — never the release key, which signs
    /// nothing that is not a release. Without a positive case the checks below
    /// would still pass if `verify_with` refused everything.
    const TEST_KEY: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IEMyNjk3OUZBRjQ5QUYyQjMKUldTejhwcjArbmxwd3J2S3ZYQmdYeXZpZ1BEZzFpMWRRL3p3RVVySmRJZVhXbTZDWko3bWNhb1AK";
    const TEST_SIGNATURE: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IHNpZ25hdHVyZSBmcm9tIHRhdXJpIHNlY3JldCBrZXkKUlVTejhwcjArbmxwd2pGemRla2ZSemQ5WnlxdG9PMXJ6aU53QjF0aTFOT0NXT0crNzNHRVlaMW5Za2w4VjBsS0UrZU9OMjN5bTBqZVVrWllPS0cwbytxVjBuN20zTENkcmdrPQp0cnVzdGVkIGNvbW1lbnQ6IHRpbWVzdGFtcDoxNzg5ODEyOTU2CWZpbGU6VXdVTm90ZXMtU2V0dXAtOS45LjkuZXhlClhZR1I0QzJtdXYzTk9OTTlKL3AwbWZoWjQ2Q1RHdklIcHRZRkZzamhuU0htZHR2WkkxQUEwcTlFTzM2SVQ2bXdHYmxzMG0yMGNFVEtRZS9xc2pidkFRPT0K";
    const TEST_SETUP: &[u8] = b"not really a setup";

    /// What the check has to say yes to: the bytes that were signed, under the
    /// name the signature carries.
    #[test]
    fn a_setup_signed_for_that_name_verifies() {
        assert!(verify_with(
            TEST_KEY,
            TEST_SETUP,
            TEST_SIGNATURE,
            &release_file_name("9.9.9", Install::Setup, "x86_64").unwrap()
        ));
    }

    /// And the case the second check is there for: a file that was swapped
    /// between the download and the start, under a signature that is otherwise
    /// entirely valid.
    #[test]
    fn other_bytes_under_the_same_signature_are_refused() {
        assert!(!verify_with(
            TEST_KEY,
            b"not really a setup either",
            TEST_SIGNATURE,
            &release_file_name("9.9.9", Install::Setup, "x86_64").unwrap()
        ));
    }

    #[test]
    fn garbage_never_verifies() {
        assert!(!verify_with("", b"setup", "", "UwUNotes-Setup-1.0.0.exe"));
        assert!(!verify_with(
            "bm90IGEga2V5",
            b"setup",
            "bm90IGEgc2lnbmF0dXJl",
            "UwUNotes-Setup-1.0.0.exe"
        ));
    }

    /// The second check exists for the file on disk, so it has to fail on bytes
    /// the release key never signed — whatever the feed said about them.
    #[test]
    fn a_setup_the_release_key_did_not_sign_is_refused() {
        assert!(!verify_with(
            RELEASE_KEY,
            b"a setup nobody signed",
            "AAAA",
            "UwUNotes-Setup-1.0.0.exe"
        ));
    }

    /// Nothing signs the feed, so an old but properly signed setup could be
    /// offered under a new version number. The name inside the signature is
    /// what makes that noticeable.
    #[test]
    fn the_signature_must_name_the_setup_the_feed_promised() {
        let comment = "timestamp:1789000000\tfile:UwUNotes-Setup-0.2.0.exe";
        assert!(signs_file(comment, "UwUNotes-Setup-0.2.0.exe"));
        assert!(!signs_file(comment, "UwUNotes-Setup-0.3.0.exe"));
        assert!(!signs_file(
            "timestamp:1789000000",
            "UwUNotes-Setup-0.3.0.exe"
        ));
    }
}

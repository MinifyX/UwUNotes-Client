//! The update feed, read without `tauri-plugin-updater`: for the native app.
//!
//! The feed is the one the Tauri app reads (`latest.json` on the `updates`
//! branch, written by `scripts/update-feed.mjs`), and so is the key that signs
//! what it points at. Reading the feed only says *which* file to download; the
//! file itself is trusted only once [`crate::verify`] has checked it against
//! [`RELEASE_KEY`] under the name [`crate::release_file_name`] expects.

use std::collections::HashMap;

use serde::Deserialize;

use crate::{Install, Package};

/// Where every copy looks for a newer version. Same as `tauri.conf.json`.
pub const FEED: &str =
    "https://raw.githubusercontent.com/MinifyX/UwUNotes-Client/updates/latest.json";

/// The minisign key the releases are signed with (id `665FE923BCD2E6A4`), as
/// `tauri.conf.json` carries it. A test keeps the two the same.
pub const RELEASE_KEY: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IDY2NUZFOTIzQkNEMkU2QTQKUldTazV0SzhJK2xmWmphYVBuN3cwNW1xTDRCbHhNb20yOGtBeW10eHlTbUhCTFRaSWdPL21tdnMK";

#[derive(Debug, Deserialize)]
struct Feed {
    version: String,
    notes: Option<String>,
    #[serde(default)]
    platforms: HashMap<String, Entry>,
}

/// One platform's file in the feed.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Entry {
    pub url: String,
    pub signature: String,
}

/// A newer version than this copy, and what this copy would download for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offer {
    pub version: String,
    pub notes: Option<String>,
    pub entry: Entry,
}

/// The feed key a copy looks itself up under, the way `tauri-plugin-updater`
/// builds it: `<os>-<arch>`, with `-deb`/`-rpm` for a package copy.
pub fn platform_key(install: Install, os: &str, arch: &str) -> String {
    let os = if os == "macos" { "darwin" } else { os };
    match install {
        Install::Package(Package::Deb) => format!("{os}-{arch}-deb"),
        Install::Package(Package::Rpm) => format!("{os}-{arch}-rpm"),
        _ => format!("{os}-{arch}"),
    }
}

/// What the feed offers this copy: `Ok(None)` when it is up to date or the
/// feed does not name its platform; `Err` when the feed is not a feed.
pub fn offer(feed: &str, current: &str, key: &str) -> Result<Option<Offer>, String> {
    let feed: Feed =
        serde_json::from_str(feed).map_err(|e| format!("The update feed is unreadable: {e}"))?;
    let parse = |v: &str| semver::Version::parse(v.trim_start_matches('v'));
    let newest =
        parse(&feed.version).map_err(|e| format!("The feed's version is unreadable: {e}"))?;
    let current = parse(current).map_err(|e| format!("This copy's version is unreadable: {e}"))?;
    if newest <= current {
        return Ok(None);
    }
    Ok(feed.platforms.get(key).cloned().map(|entry| Offer {
        version: feed.version,
        notes: feed.notes,
        entry,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    const FEED_JSON: &str = r#"{
        "version": "3.0.1",
        "notes": "Neu",
        "pub_date": "2026-12-12T00:00:00Z",
        "platforms": {
            "windows-x86_64": { "url": "https://github.com/x/UwUNotes-windows-x64-setup.exe", "signature": "c2ln" },
            "linux-x86_64-deb": { "url": "https://github.com/x/UwUNotes-linux-x64.deb", "signature": "ZGVi" }
        }
    }"#;

    #[test]
    fn keys_are_the_ones_the_feed_writes() {
        assert_eq!(
            platform_key(Install::Setup, "windows", "x86_64"),
            "windows-x86_64"
        );
        assert_eq!(
            platform_key(Install::Setup, "windows", "aarch64"),
            "windows-aarch64"
        );
        assert_eq!(
            platform_key(Install::ByHand, "macos", "aarch64"),
            "darwin-aarch64"
        );
        assert_eq!(
            platform_key(Install::Package(Package::Deb), "linux", "x86_64"),
            "linux-x86_64-deb"
        );
        assert_eq!(
            platform_key(Install::ByHand, "linux", "aarch64"),
            "linux-aarch64"
        );
    }

    #[test]
    fn a_newer_version_is_offered_with_this_platforms_file() {
        let offer = offer(FEED_JSON, "3.0.0", "windows-x86_64")
            .unwrap()
            .unwrap();
        assert_eq!(offer.version, "3.0.1");
        assert_eq!(offer.notes.as_deref(), Some("Neu"));
        assert_eq!(offer.entry.signature, "c2ln");
    }

    #[test]
    fn nothing_is_offered_when_up_to_date_or_for_a_platform_the_feed_lacks() {
        assert_eq!(offer(FEED_JSON, "3.0.1", "windows-x86_64").unwrap(), None);
        assert_eq!(offer(FEED_JSON, "3.1.0", "windows-x86_64").unwrap(), None);
        assert_eq!(offer(FEED_JSON, "3.0.0", "darwin-aarch64").unwrap(), None);
        // A beta is older than the finished version of the same number.
        assert!(offer(FEED_JSON, "3.0.1-beta.2", "windows-x86_64")
            .unwrap()
            .is_some());
    }

    #[test]
    fn a_feed_that_is_not_one_is_an_error_not_an_offer() {
        assert!(offer("<html>rate limited</html>", "3.0.0", "windows-x86_64").is_err());
        assert!(offer(
            r#"{"version":"neu","platforms":{}}"#,
            "3.0.0",
            "windows-x86_64"
        )
        .is_err());
    }

    /// The native app has no tauri.conf.json of its own; it must trust the
    /// same key and ask the same feed as the Tauri app does.
    #[test]
    fn key_and_feed_match_the_tauri_app() {
        let conf: serde_json::Value = serde_json::from_str(include_str!(
            "../../../apps/desktop/src-tauri/tauri.conf.json"
        ))
        .unwrap();
        let updater = &conf["plugins"]["updater"];
        assert_eq!(updater["pubkey"], RELEASE_KEY);
        assert_eq!(updater["endpoints"][0], FEED);
    }
}

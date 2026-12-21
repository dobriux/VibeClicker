//! Self-update from GitHub releases.
//!
//! The release workflow publishes `VibeClicker.exe` (portable) and
//! `VibeClicker-Setup.exe` (installer), each with a `.sha256` file, to a GitHub
//! release tagged `vX.Y.Z`. The app compares that tag with its own version.
//!
//! * Installed copy (the installer's uninstaller sits next to the exe): download
//!   the new installer, verify it and run it silently. It closes the app,
//!   upgrades it (so Windows "Installed apps" shows the right version) and
//!   starts it again.
//! * Portable copy: download the new exe, verify it, swap it in and restart.
//! * macOS: download VibeClicker-macOS.zip (the .app), verify it, swap the
//!   .app bundle in place and open the new one.

use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::sync::{Arc, Mutex};

pub const REPO: &str = "dobriux/VibeClicker";
pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
/// The file this platform updates from (and its checksum).
#[cfg(not(target_os = "macos"))]
const EXE_ASSET: &str = "VibeClicker.exe";
#[cfg(not(target_os = "macos"))]
const SHA_ASSET: &str = "VibeClicker.exe.sha256";
#[cfg(target_os = "macos")]
const EXE_ASSET: &str = "VibeClicker-macOS.zip";
#[cfg(target_os = "macos")]
const SHA_ASSET: &str = "VibeClicker-macOS.zip.sha256";
const SETUP_ASSET: &str = "VibeClicker-Setup.exe";
const SETUP_SHA_ASSET: &str = "VibeClicker-Setup.exe.sha256";
const USER_AGENT: &str = concat!("VibeClicker-updater/", env!("CARGO_PKG_VERSION"));

#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub version: semver::Version,
    pub page_url: String,
    exe_url: String,
    sha_url: String,
    /// Installer and its checksum, if the release has them.
    setup: Option<(String, String)>,
    /// What changed, from the release description.
    pub notes: Vec<Note>,
}

/// One line of release notes.
#[derive(Clone, Debug, PartialEq)]
pub enum Note {
    Heading(String),
    Item(String),
}

/// Turn a release description into headings and bullet points.
///
/// The release workflow writes one `## subject` section per commit with the
/// commit body (`- ` bullets, wrapped onto indented lines) below it.
pub fn parse_notes(body: &str) -> Vec<Note> {
    let mut notes: Vec<Note> = Vec::new();
    for raw in body.lines() {
        let line = raw.trim_end();
        let text = line.trim();
        if text.is_empty()
            || text.contains("Full Changelog")
            || text.starts_with("Co-Authored-By:")
            || text.starts_with("Signed-off-by:")
        {
            continue;
        }
        let clean = |t: &str| t.replace("**", "").replace('`', "");
        if let Some(h) = text.strip_prefix('#') {
            notes.push(Note::Heading(clean(h.trim_start_matches('#').trim())));
        } else if let Some(item) = text.strip_prefix("- ").or_else(|| text.strip_prefix("* ")) {
            notes.push(Note::Item(clean(item.trim())));
        } else if line.starts_with(char::is_whitespace)
            && let Some(Note::Item(last)) = notes.last_mut()
        {
            // A wrapped bullet continues on an indented line.
            last.push(' ');
            last.push_str(&clean(text));
        } else {
            notes.push(Note::Item(clean(text)));
        }
    }
    notes.truncate(60);
    notes
}

#[derive(Clone, Debug, PartialEq)]
pub enum UpdateState {
    Idle,
    Checking,
    UpToDate,
    Available(Release),
    Installing,
    Failed(String),
}

#[derive(Deserialize)]
struct GhRelease {
    tag_name: String,
    html_url: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    assets: Vec<GhAsset>,
    #[serde(default)]
    body: Option<String>,
}

#[derive(Deserialize)]
struct GhAsset {
    name: String,
    browser_download_url: String,
}

fn parse_release(gh: GhRelease) -> Option<Release> {
    if gh.draft || gh.prerelease {
        return None;
    }
    let version = semver::Version::parse(gh.tag_name.trim_start_matches('v')).ok()?;
    let url = |name: &str| {
        gh.assets
            .iter()
            .find(|a| a.name == name)
            .map(|a| a.browser_download_url.clone())
    };
    Some(Release {
        exe_url: url(EXE_ASSET)?,
        sha_url: url(SHA_ASSET)?,
        setup: url(SETUP_ASSET).zip(url(SETUP_SHA_ASSET)),
        page_url: gh.html_url.clone(),
        notes: parse_notes(gh.body.as_deref().unwrap_or_default()),
        version,
    })
}

fn is_newer(release: &Release) -> bool {
    semver::Version::parse(CURRENT_VERSION).is_ok_and(|cur| release.version > cur)
}

/// The HTTP client. On macOS it uses Apple's TLS (the system certificates).
fn agent() -> &'static ureq::Agent {
    static AGENT: std::sync::LazyLock<ureq::Agent> = std::sync::LazyLock::new(|| {
        #[cfg(target_os = "macos")]
        let config = ureq::Agent::config_builder()
            .tls_config(
                ureq::tls::TlsConfig::builder()
                    .provider(ureq::tls::TlsProvider::NativeTls)
                    .build(),
            )
            .build();
        #[cfg(not(target_os = "macos"))]
        let config = ureq::Agent::config_builder().build();
        ureq::Agent::new_with_config(config)
    });
    &AGENT
}

fn get(url: &str) -> Result<ureq::http::Response<ureq::Body>, String> {
    agent()
        .get(url)
        .header("User-Agent", USER_AGENT)
        .call()
        .map_err(|e| e.to_string())
}

/// Ask GitHub for the latest release. `Ok(None)` means we're up to date.
pub fn check() -> Result<Option<Release>, String> {
    let url = format!("https://api.github.com/repos/{REPO}/releases/latest");
    let resp = agent()
        .get(&url)
        .header("User-Agent", USER_AGENT)
        .header("Accept", "application/vnd.github+json")
        .call();
    let gh: GhRelease = match resp {
        Ok(mut r) => r.body_mut().read_json().map_err(|e| e.to_string())?,
        // No release published yet.
        Err(ureq::Error::StatusCode(404)) => return Ok(None),
        Err(e) => return Err(format!("Could not reach GitHub: {e}")),
    };
    Ok(parse_release(gh).filter(is_newer))
}

/// True when this exe was installed by the installer (its uninstaller is next to it).
#[cfg(not(target_os = "macos"))]
pub fn is_installed() -> bool {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join("unins000.exe").exists()))
        .unwrap_or(false)
}

/// Download `url` and check it against the SHA-256 in `sha_url`.
fn download_verified(url: &str, sha_url: &str) -> Result<Vec<u8>, String> {
    let expected = get(sha_url)?
        .body_mut()
        .read_to_string()
        .map_err(|e| e.to_string())?;
    let expected = expected
        .split_whitespace()
        .next()
        .unwrap_or_default()
        .to_lowercase();

    let bytes = get(url)?
        .body_mut()
        .with_config()
        .limit(200 * 1024 * 1024)
        .read_to_vec()
        .map_err(|e| e.to_string())?;
    if hex::encode(Sha256::digest(&bytes)) != expected {
        return Err("Downloaded update failed its checksum check; not installing.".into());
    }
    Ok(bytes)
}

/// Download, verify and apply the update, then restart. Only returns on error.
#[cfg(not(target_os = "macos"))]
pub fn install(release: &Release) -> Result<(), String> {
    if is_installed()
        && let Some((setup_url, setup_sha_url)) = &release.setup
    {
        let bytes = download_verified(setup_url, setup_sha_url)?;
        let tmp = std::env::temp_dir().join(format!("VibeClicker-Setup-{}.exe", release.version));
        std::fs::write(&tmp, &bytes).map_err(|e| e.to_string())?;
        // The installer closes this app, upgrades it and starts it again.
        std::process::Command::new(&tmp)
            .args(["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART"])
            .spawn()
            .map_err(|e| format!("Could not start the installer: {e}"))?;
        crate::tray::remove();
        std::process::exit(0);
    }

    let bytes = download_verified(&release.exe_url, &release.sha_url)?;
    let tmp = std::env::temp_dir().join(format!("VibeClicker-{}.exe", release.version));
    std::fs::write(&tmp, &bytes).map_err(|e| e.to_string())?;
    let result =
        self_replace::self_replace(&tmp).map_err(|e| format!("Could not replace exe: {e}"));
    let _ = std::fs::remove_file(&tmp);
    result?;

    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    // The new copy waits for this one to exit (single-instance guard).
    std::process::Command::new(exe)
        .arg(crate::single::AFTER_UPDATE_FLAG)
        .spawn()
        .map_err(|e| format!("Updated, but could not restart: {e}"))?;
    crate::tray::remove();
    std::process::exit(0);
}

/// macOS: swap the whole VibeClicker.app for the new one, then open it.
/// Only returns on error.
#[cfg(target_os = "macos")]
pub fn install(release: &Release) -> Result<(), String> {
    use std::fs;
    use std::process::Command;

    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    // .../VibeClicker.app/Contents/MacOS/VibeClicker
    let bundle = exe
        .ancestors()
        .nth(3)
        .filter(|p| p.extension().is_some_and(|e| e == "app"))
        .ok_or("This copy isn't inside VibeClicker.app; download the new version from the release page.")?
        .to_path_buf();
    let parent = bundle.parent().ok_or("Could not find the app's folder")?;
    let bytes = download_verified(&release.exe_url, &release.sha_url)?;

    // Unpack next to the app, so swapping it in is a rename on the same disk.
    let staging = parent.join(format!(".VibeClicker-update-{}", release.version));
    let _ = fs::remove_dir_all(&staging);
    fs::create_dir_all(&staging).map_err(|e| {
        format!(
            "Could not write next to the app in {}: {e}",
            parent.display()
        )
    })?;
    let fail = |msg: String| {
        let _ = fs::remove_dir_all(&staging);
        Err(msg)
    };
    let zip = staging.join("update.zip");
    if let Err(e) = fs::write(&zip, &bytes) {
        return fail(e.to_string());
    }
    let unpacked = Command::new("/usr/bin/ditto")
        .args(["-x", "-k"])
        .arg(&zip)
        .arg(&staging)
        .status();
    let new_app = staging.join("VibeClicker.app");
    if !unpacked.is_ok_and(|s| s.success()) || !new_app.join("Contents/MacOS").is_dir() {
        return fail("Could not unpack the update.".into());
    }
    let old_app = staging.join("old.app");
    if let Err(e) = fs::rename(&bundle, &old_app) {
        return fail(format!("Could not replace the app: {e}"));
    }
    if let Err(e) = fs::rename(&new_app, &bundle) {
        let _ = fs::rename(&old_app, &bundle);
        return fail(format!("Could not replace the app: {e}"));
    }
    let _ = fs::remove_dir_all(&staging);

    // The new copy waits for this one to exit (single-instance guard).
    Command::new("/usr/bin/open")
        .arg("-n")
        .arg(&bundle)
        .args(["--args", crate::single::AFTER_UPDATE_FLAG])
        .spawn()
        .map_err(|e| format!("Updated, but could not restart: {e}"))?;
    std::process::exit(0);
}

/// Run a check in the background, writing the result into `state`.
pub fn spawn_check(state: Arc<Mutex<UpdateState>>, ctx: egui::Context) {
    *state.lock().unwrap() = UpdateState::Checking;
    std::thread::spawn(move || {
        let s = match check() {
            Ok(Some(r)) => UpdateState::Available(r),
            Ok(None) => UpdateState::UpToDate,
            Err(e) => UpdateState::Failed(e),
        };
        *state.lock().unwrap() = s;
        ctx.request_repaint();
    });
}

pub fn spawn_install(state: Arc<Mutex<UpdateState>>, release: Release, ctx: egui::Context) {
    *state.lock().unwrap() = UpdateState::Installing;
    std::thread::spawn(move || {
        if let Err(e) = install(&release) {
            *state.lock().unwrap() = UpdateState::Failed(e);
            ctx.request_repaint();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_from_workflow_body() {
        let body = "## Add click sequences\n\n- Sequence: a fourth option. A list of\n  steps, clicked in order.\n- Profiles: named setups.\n\n## Fix tray\n\nShowing the window works again.\nCo-Authored-By: Someone <a@b.c>\n";
        assert_eq!(
            parse_notes(body),
            vec![
                Note::Heading("Add click sequences".into()),
                Note::Item("Sequence: a fourth option. A list of steps, clicked in order.".into()),
                Note::Item("Profiles: named setups.".into()),
                Note::Heading("Fix tray".into()),
                Note::Item("Showing the window works again.".into()),
            ]
        );
    }

    #[test]
    fn notes_skip_changelog_link_and_markdown() {
        let body = "**Full Changelog**: https://example.invalid/compare/v1...v2";
        assert!(parse_notes(body).is_empty());
        assert_eq!(
            parse_notes("* Use `--after-update` **now**"),
            vec![Note::Item("Use --after-update now".into())]
        );
    }

    fn gh(tag: &str, assets: &[&str]) -> GhRelease {
        GhRelease {
            tag_name: tag.into(),
            html_url: "https://example.invalid/release".into(),
            draft: false,
            prerelease: false,
            body: None,
            assets: assets
                .iter()
                .map(|n| GhAsset {
                    name: (*n).into(),
                    browser_download_url: format!("https://example.invalid/{n}"),
                })
                .collect(),
        }
    }

    #[test]
    fn parses_release_with_both_assets() {
        let r = parse_release(gh("v99.0.0", &[EXE_ASSET, SHA_ASSET])).unwrap();
        assert_eq!(r.version, semver::Version::new(99, 0, 0));
        assert!(r.exe_url.ends_with(EXE_ASSET));
        assert!(r.setup.is_none());
        assert!(is_newer(&r));
    }

    #[test]
    fn picks_up_installer_assets() {
        let r = parse_release(gh(
            "v1.2.3",
            &[EXE_ASSET, SHA_ASSET, SETUP_ASSET, SETUP_SHA_ASSET],
        ))
        .unwrap();
        let (setup, sha) = r.setup.unwrap();
        assert!(setup.ends_with(SETUP_ASSET));
        assert!(sha.ends_with(SETUP_SHA_ASSET));
        // Installer without its checksum is ignored.
        let r = parse_release(gh("v1.2.3", &[EXE_ASSET, SHA_ASSET, SETUP_ASSET])).unwrap();
        assert!(r.setup.is_none());
    }

    #[test]
    fn rejects_release_missing_assets_or_bad_tag() {
        assert!(parse_release(gh("v1.0.0", &[EXE_ASSET])).is_none());
        assert!(parse_release(gh("latest", &[EXE_ASSET, SHA_ASSET])).is_none());
    }

    #[test]
    fn same_or_older_version_is_not_an_update() {
        let r = parse_release(gh(&format!("v{CURRENT_VERSION}"), &[EXE_ASSET, SHA_ASSET])).unwrap();
        assert!(!is_newer(&r));
        let r = parse_release(gh("v0.0.1", &[EXE_ASSET, SHA_ASSET])).unwrap();
        assert!(!is_newer(&r));
    }
}

//! Self-update from GitHub releases.
//!
//! The release workflow publishes `VibeClicker.exe` and `VibeClicker.exe.sha256`
//! to a GitHub release tagged `vX.Y.Z`. The app compares that tag with its own
//! version, downloads the exe, checks the SHA-256, swaps itself out and restarts.

use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::sync::{Arc, Mutex};

pub const REPO: &str = "dobriux/VibeClicker";
pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
const EXE_ASSET: &str = "VibeClicker.exe";
const SHA_ASSET: &str = "VibeClicker.exe.sha256";
const USER_AGENT: &str = concat!("VibeClicker-updater/", env!("CARGO_PKG_VERSION"));

#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub version: semver::Version,
    pub page_url: String,
    exe_url: String,
    sha_url: String,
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
        page_url: gh.html_url.clone(),
        version,
    })
}

fn is_newer(release: &Release) -> bool {
    semver::Version::parse(CURRENT_VERSION).is_ok_and(|cur| release.version > cur)
}

fn get(url: &str) -> Result<ureq::http::Response<ureq::Body>, String> {
    ureq::get(url)
        .header("User-Agent", USER_AGENT)
        .call()
        .map_err(|e| e.to_string())
}

/// Ask GitHub for the latest release. `Ok(None)` means we're up to date.
pub fn check() -> Result<Option<Release>, String> {
    let url = format!("https://api.github.com/repos/{REPO}/releases/latest");
    let resp = ureq::get(&url)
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

/// Download, verify, replace the running exe and restart. Only returns on error.
pub fn install(release: &Release) -> Result<(), String> {
    let expected = get(&release.sha_url)?
        .body_mut()
        .read_to_string()
        .map_err(|e| e.to_string())?;
    let expected = expected
        .split_whitespace()
        .next()
        .unwrap_or_default()
        .to_lowercase();

    let bytes = get(&release.exe_url)?
        .body_mut()
        .with_config()
        .limit(200 * 1024 * 1024)
        .read_to_vec()
        .map_err(|e| e.to_string())?;
    let actual = hex::encode(Sha256::digest(&bytes));
    if actual != expected {
        return Err("Downloaded update failed its checksum check; not installing.".into());
    }

    let tmp = std::env::temp_dir().join(format!("VibeClicker-{}.exe", release.version));
    std::fs::write(&tmp, &bytes).map_err(|e| e.to_string())?;
    let result =
        self_replace::self_replace(&tmp).map_err(|e| format!("Could not replace exe: {e}"));
    let _ = std::fs::remove_file(&tmp);
    result?;

    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    std::process::Command::new(exe)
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

    fn gh(tag: &str, assets: &[&str]) -> GhRelease {
        GhRelease {
            tag_name: tag.into(),
            html_url: "https://example.invalid/release".into(),
            draft: false,
            prerelease: false,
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
        assert!(is_newer(&r));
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

//! New versions of the app, from its releases on GitHub. A copy put here by
//! the installer fetches and installs them itself, through Velopack. One from
//! a package, such as the RPM, only learns that there is one.
//!
//! Installing closes every running copy of the app without asking, so callers
//! make sure that this one has nothing to lose and that there is no other.

use std::ffi::OsString;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use velopack::sources::{GithubSource, NoneSource};
use velopack::{UpdateCheck, UpdateInfo, UpdateManager, VelopackApp};

const REPO: &str = env!("CARGO_PKG_REPOSITORY");

/// A version newer than this one.
pub struct Update {
    pub version: String,
    /// `None` where the app came from a package.
    package: Option<(UpdateManager, Box<UpdateInfo>)>,
}

impl Update {
    /// Whether [`fetch`](Self::fetch) and [`install`](Self::install) work here.
    pub fn installs_itself(&self) -> bool {
        self.package.is_some()
    }

    /// Downloads the update and checks it against its checksum. `progress`
    /// hears how much is done, from 0 to 1.
    pub fn fetch(&self, mut progress: impl FnMut(f32) + Send) -> Result<(), String> {
        let (manager, info) = self.package.as_ref().ok_or(NOT_HERE)?;
        let (tx, rx) = mpsc::channel();
        thread::scope(|s| {
            s.spawn(move || {
                for percent in rx {
                    progress(f32::from(percent) / 100.0);
                }
            });
            manager.download_updates(info, Some(tx))
        })
        .map_err(|e| e.to_string())
    }

    /// Installs the fetched update as soon as this process has ended, then
    /// starts the new version with `args`.
    pub fn install(&self, args: Vec<OsString>) -> Result<(), String> {
        let (manager, info) = self.package.as_ref().ok_or(NOT_HERE)?;
        manager
            .wait_exit_then_apply_updates(&info.TargetFullRelease, false, true, args)
            .map_err(|e| e.to_string())
    }

    #[cfg(test)]
    pub fn from_package(version: &str) -> Self {
        Self {
            version: version.to_owned(),
            package: None,
        }
    }
}

const NOT_HERE: &str = "this copy was not put here by the installer";

/// The page with the newest version and what changed in it.
pub fn page() -> String {
    format!("{REPO}/releases/latest")
}

/// To be called first thing: does what the installer starts the app for, then
/// installs an update that was fetched earlier. Either may end the process.
/// `others_running` tells whether another copy of the app is open.
pub fn at_start(others_running: impl FnOnce() -> bool) {
    // Velopack reads the arguments as text and panics where they are not.
    if std::env::args_os().any(|a| a.to_str().is_none()) {
        return;
    }
    let mut just_installed = false;
    VelopackApp::build()
        // It would close other copies without asking.
        .set_auto_apply_on_startup(false)
        .on_restarted(|_| just_installed = true)
        .run();
    // Also after a failed attempt: then the old version goes on.
    if just_installed {
        return;
    }
    let Ok(manager) = UpdateManager::new(NoneSource {}, None, None) else {
        return;
    };
    if let Some(fetched) = manager.get_update_pending_restart()
        && !others_running()
    {
        let args: Vec<OsString> = std::env::args_os().skip(1).collect();
        // Only returns if it fails; the app then starts as it is.
        let _ = manager.apply_updates_and_restart_with_args(&fetched, args);
    }
}

/// Asks GitHub for a newer version. Takes a moment: not for the UI thread.
pub fn look() -> Result<Option<Update>, String> {
    match UpdateManager::new(GithubSource::new(REPO, None, false), None, None) {
        Ok(manager) => available(manager),
        Err(velopack::Error::NotInstalled(_)) => newest_release(),
        Err(e) => Err(e.to_string()),
    }
}

fn available(manager: UpdateManager) -> Result<Option<Update>, String> {
    match manager.check_for_updates().map_err(|e| e.to_string())? {
        UpdateCheck::UpdateAvailable(info) => Ok(Some(Update {
            version: info.TargetFullRelease.Version.clone(),
            package: Some((manager, info)),
        })),
        UpdateCheck::NoUpdateAvailable | UpdateCheck::RemoteIsEmpty => Ok(None),
    }
}

/// For copies Velopack knows nothing of: the newest release's number.
fn newest_release() -> Result<Option<Update>, String> {
    let api = REPO.replacen("https://github.com/", "https://api.github.com/repos/", 1);
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(30)))
        .build()
        .into();
    let answer = agent
        .get(format!("{api}/releases/latest"))
        .header("Accept", "application/vnd.github+json")
        .call();
    let text = match answer {
        Ok(mut a) => a.body_mut().read_to_string().map_err(|e| e.to_string())?,
        // Nothing has been released yet.
        Err(ureq::Error::StatusCode(404)) => return Ok(None),
        Err(e) => return Err(e.to_string()),
    };
    Ok(
        newer(&text, env!("CARGO_PKG_VERSION")).map(|version| Update {
            version,
            package: None,
        }),
    )
}

/// The version of the release GitHub describes in `json`, if it is newer than
/// `ours`.
fn newer(json: &str, ours: &str) -> Option<String> {
    let release: serde_json::Value = serde_json::from_str(json).ok()?;
    let tag = release["tag_name"].as_str()?;
    let version = tag.strip_prefix('v').unwrap_or(tag);
    let (theirs, ours) = (
        semver::Version::parse(version).ok()?,
        semver::Version::parse(ours).ok()?,
    );
    (theirs > ours).then(|| version.to_owned())
}

#[cfg(test)]
pub mod tests {
    use std::path::{Path, PathBuf};
    use std::{fs, process};

    use velopack::locator::VelopackLocatorConfig;
    use velopack::sources::FileSource;

    use super::*;

    #[test]
    fn only_a_higher_version_is_news() {
        let release = |tag: &str| format!(r#"{{"tag_name": "{tag}", "assets": []}}"#);
        assert_eq!(newer(&release("v0.2.0"), "0.1.0").as_deref(), Some("0.2.0"));
        // As numbers, not as text.
        assert_eq!(
            newer(&release("v0.10.0"), "0.9.0").as_deref(),
            Some("0.10.0")
        );
        for tag in ["v0.1.0", "v0.0.9", "v0.1.0-beta", "nightly", ""] {
            assert_eq!(newer(&release(tag), "0.1.0"), None, "{tag}");
        }
        assert_eq!(newer("not found", "0.1.0"), None);
    }

    /// An installed 0.1.0 in `dir`, looking for updates in `dir/feed`.
    fn installed(dir: &Path) -> UpdateManager {
        let app = dir.join("app");
        fs::create_dir_all(app.join("packages")).expect("dir");
        if !app.join("Update").exists() {
            fs::write(app.join("Update"), "").expect("updater");
        }
        fs::write(
            app.join("sq.version"),
            r#"<?xml version="1.0" encoding="utf-8"?>
<package xmlns="http://schemas.microsoft.com/packaging/2010/07/nuspec.xsd"><metadata>
<id>PaddleCompare</id><version>0.1.0</version><title>PaddleCompare</title><authors>Test</authors>
<description>Test</description><mainExe>paddlecompare</mainExe><channel>test</channel>
</metadata></package>"#,
        )
        .expect("manifest");
        let locator = VelopackLocatorConfig {
            RootAppDir: app.clone(),
            UpdateExePath: app.join("Update"),
            PackagesDir: app.join("packages"),
            ManifestPath: app.join("sq.version"),
            CurrentBinaryDir: app.clone(),
            IsPortable: false,
        };
        UpdateManager::new(FileSource::new(dir.join("feed")), None, Some(locator)).expect("manager")
    }

    /// Offers `version` in `dir/feed`, whose package should hold "the new app".
    fn offer(dir: &Path, version: &str, holds: &str) -> PathBuf {
        let feed = dir.join("feed");
        fs::create_dir_all(&feed).expect("dir");
        let name = format!("PaddleCompare-{version}-test-full.nupkg");
        fs::write(feed.join(&name), holds).expect("package");
        fs::write(
            feed.join("releases.test.json"),
            format!(
                r#"{{"Assets": [{{"PackageId": "PaddleCompare", "Version": "{version}", "Type": "Full",
                "FileName": "{name}", "Size": 11, "SHA1": "{SHA1}", "SHA256": "{SHA256}"}}]}}"#
            ),
        )
        .expect("feed");
        dir.join("app/packages").join(name)
    }

    /// An update to `version` for an app installed in `dir`.
    #[cfg(all(feature = "ffmpeg", target_os = "linux"))] // for `app::end_to_end`
    pub fn offered(dir: &Path, version: &str) -> Update {
        let manager = installed(dir);
        offer(dir, version, "the new app");
        available(manager).expect("look").expect("news")
    }

    /// Of "the new app".
    const SHA1: &str = "0a9f3dec1d1443825e3b256fb366af26fc97f252";
    const SHA256: &str = "8db16634afbe5aa693b640f1f04138f752b2fe98ab8747e1e7c1c32858341bc8";

    #[test]
    fn an_update_is_found_and_fetched_whole_or_not_at_all() {
        let dir = std::env::temp_dir().join(format!("rvc-update-{}", process::id()));
        let _ = fs::remove_dir_all(&dir);
        let manager = installed(&dir);

        offer(&dir, "0.1.0", "the new app");
        assert!(available(manager.clone()).expect("look").is_none());

        let package = offer(&dir, "0.2.0", "the new app");
        let update = available(manager.clone()).expect("look").expect("news");
        assert_eq!(update.version, "0.2.0");
        assert!(update.installs_itself());
        update
            .fetch(|p| assert!((0.0..=1.0).contains(&p)))
            .expect("fetch");
        assert_eq!(fs::read_to_string(&package).expect("read"), "the new app");

        // Damaged or tampered with on the way: refused and not kept.
        let package = offer(&dir, "0.3.0", "the bad app");
        let update = available(manager).expect("look").expect("news");
        assert!(update.fetch(|_| ()).is_err());
        assert!(!package.exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_copy_from_a_package_does_not_install_updates() {
        let update = Update::from_package("0.2.0");
        assert!(!update.installs_itself());
        assert!(update.fetch(|_| ()).is_err() && update.install(Vec::new()).is_err());
    }
}

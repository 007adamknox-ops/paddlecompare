//! New versions of the app, from its releases on GitHub. A copy put here by
//! the installer, or an AppImage, fetches and installs them itself, through
//! Velopack. One from a package, such as the RPM, only learns that there is one.
//!
//! Installing closes every running copy of the app without asking, so callers
//! make sure that this one has nothing to lose and that there is no other.

use std::ffi::OsString;
use std::fs::File;
use std::io::{Read, Write};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant};

use velopack::bundle::Manifest;
#[cfg(not(target_os = "linux"))]
use velopack::locator::VelopackLocatorConfig;
use velopack::sources::{GithubSource, NoneSource, UpdateSource};
use velopack::{
    UpdateCheck, UpdateInfo, UpdateManager, VelopackApp, VelopackAsset, VelopackAssetFeed,
};

#[cfg(target_os = "linux")]
use appimage::place;

const REPO: &str = env!("CARGO_PKG_REPOSITORY");

/// How long to wait for an answer, or for the next piece of a download.
const PATIENCE: Duration = Duration::from_secs(60);

/// A version newer than this one.
pub struct Update {
    pub version: String,
    /// `None` where the app came from a package.
    package: Option<(UpdateManager, Box<UpdateInfo>)>,
    /// Ends a running [`fetch`](Self::fetch).
    cancelled: Arc<AtomicBool>,
}

impl Update {
    /// Whether [`fetch`](Self::fetch) and [`install`](Self::install) work here.
    pub fn installs_itself(&self) -> bool {
        self.package.is_some()
    }

    /// Ends [`fetch`](Self::fetch) with an error, or lets the next one run.
    pub fn set_cancelled(&self, on: bool) {
        self.cancelled.store(on, Ordering::Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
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
            cancelled: Arc::default(),
        }
    }
}

/// The releases, for Velopack. Its own way of fetching a file cannot be
/// stopped and waits for ever on a connection that has died.
struct Releases<L> {
    /// Tells which files there are.
    list: L,
    /// Where the files of each release are, in a folder named by its tag.
    files: String,
    patience: Duration,
    cancelled: Arc<AtomicBool>,
}

impl<L: UpdateSource> UpdateSource for Releases<L> {
    fn get_release_feed(
        &self,
        channel: &str,
        app: &Manifest,
        user: &str,
    ) -> Result<VelopackAssetFeed, velopack::Error> {
        self.list.get_release_feed(channel, app, user)
    }

    fn download_release_entry(
        &self,
        asset: &VelopackAsset,
        to: &Path,
        progress: Option<Sender<i16>>,
    ) -> Result<(), velopack::Error> {
        let url = format!("{}/v{}/{}", self.files, asset.Version, asset.FileName);
        let mut told = 0;
        self.download(&url, to, |done| {
            let percent = (done * 100 / asset.Size.max(1)).min(100) as i16;
            if percent > told
                && let Some(progress) = &progress
            {
                told = percent;
                let _ = progress.send(percent);
            }
        })
        .map_err(velopack::Error::Other)
    }
}

impl<L> Releases<L> {
    /// `progress` hears how many bytes are there.
    fn download(&self, url: &str, to: &Path, mut progress: impl FnMut(u64)) -> Result<(), String> {
        // Nothing wakes a thread that waits for a dead connection, so that is
        // left to one of its own. It ends once nobody listens to it.
        let (tx, rx) = mpsc::sync_channel::<Result<Vec<u8>, String>>(4);
        let (url, patience) = (url.to_owned(), self.patience);
        let read = move || {
            let agent: ureq::Agent = ureq::Agent::config_builder()
                .timeout_connect(Some(patience))
                .timeout_recv_response(Some(patience))
                .build()
                .into();
            let mut body = match agent.get(&url).call() {
                Ok(answer) => answer.into_body().into_reader(),
                Err(e) => {
                    let _ = tx.send(Err(e.to_string()));
                    return;
                }
            };
            loop {
                let mut piece = vec![0; 64 << 10];
                let read = match body.read(&mut piece) {
                    Ok(0) => return,
                    Ok(n) => {
                        piece.truncate(n);
                        Ok(piece)
                    }
                    Err(e) => Err(e.to_string()),
                };
                if tx.send(read).is_err() {
                    return;
                }
            }
        };
        thread::Builder::new()
            .name("update-download".into())
            .spawn(read)
            .map_err(|e| e.to_string())?;

        let mut file = File::create(to).map_err(|e| e.to_string())?;
        let (mut done, mut heard) = (0, Instant::now());
        loop {
            if self.cancelled.load(Ordering::Relaxed) {
                return Err("cancelled".to_owned());
            }
            match rx.recv_timeout(Duration::from_millis(100)) {
                Ok(piece) => {
                    let piece = piece?;
                    file.write_all(&piece).map_err(|e| e.to_string())?;
                    done += piece.len() as u64;
                    heard = Instant::now();
                    progress(done);
                }
                Err(RecvTimeoutError::Timeout) if heard.elapsed() > self.patience => {
                    return Err(NO_ANSWER.to_owned());
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return Ok(()),
            }
        }
    }
}

const NO_ANSWER: &str = "nothing more came over the internet connection";

/// What `work` returns, or an error if that takes longer than `limit`. The
/// work itself is then left behind.
fn in_time<T: Send + 'static>(
    limit: Duration,
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    let (tx, rx) = mpsc::channel();
    thread::Builder::new()
        .name("updates-look".into())
        .spawn(move || tx.send(work()))
        .map_err(|e| e.to_string())?;
    rx.recv_timeout(limit)
        .unwrap_or_else(|_| Err(NO_ANSWER.to_owned()))
}

const NOT_HERE: &str = "this copy was not put here by the installer";

/// Where the parts of this copy are, or `None` if it does not update itself.
/// The inner `None` leaves finding them to Velopack.
#[cfg(not(target_os = "linux"))]
fn place() -> Option<Option<VelopackLocatorConfig>> {
    Some(None)
}

#[cfg(target_os = "linux")]
mod appimage {
    use std::path::{Path, PathBuf};

    use velopack::locator::VelopackLocatorConfig;

    /// Not left to Velopack: it would keep fetched updates in `/var/tmp`, where
    /// any user of the computer could put one for this app to install.
    pub fn place() -> Option<Option<VelopackLocatorConfig>> {
        let file = PathBuf::from(std::env::var_os("APPIMAGE")?);
        let programs = std::env::current_exe().ok()?.parent()?.to_owned();
        let updates = crate::dirs::cache()?.join("updates");
        of(file, programs, updates).map(Some)
    }

    /// For the AppImage `file`, opened with its programs in `programs`.
    pub fn of(file: PathBuf, programs: PathBuf, updates: PathBuf) -> Option<VelopackLocatorConfig> {
        let (updater, manifest) = (programs.join("UpdateNix"), programs.join("sq.version"));
        // Another program's AppImage may have started this one.
        let ours = updater.is_file() && manifest.is_file() && file.is_file();
        // Anywhere else Velopack would ask for the administrator's password.
        (ours && file.parent().is_some_and(writable)).then_some(VelopackLocatorConfig {
            RootAppDir: file,
            UpdateExePath: updater,
            PackagesDir: updates,
            ManifestPath: manifest,
            CurrentBinaryDir: programs,
            IsPortable: true,
        })
    }

    fn writable(folder: &Path) -> bool {
        use std::os::unix::ffi::OsStrExt;
        std::ffi::CString::new(folder.as_os_str().as_bytes())
            // SAFETY: a valid C string that lives through the call.
            .is_ok_and(|f| unsafe { libc::access(f.as_ptr(), libc::W_OK) } == 0)
    }
}

/// The page with the newest version and what changed in it.
pub fn page() -> String {
    format!("{REPO}/releases/latest")
}

/// Where the RPM tells Fedora to look for new versions.
const SOURCE: &str = "/etc/yum.repos.d/paddlecompare.repo";

/// Whether new versions of this copy come with the system's updates.
pub fn come_with_the_system() -> bool {
    let app = std::env::current_exe().unwrap_or_default();
    cfg!(target_os = "linux")
        && app.starts_with("/usr/bin")
        && std::fs::read_to_string(SOURCE).is_ok_and(|s| is_on(&s))
}

/// Whether the update source that `text` describes is used.
fn is_on(text: &str) -> bool {
    let set = |l: &str| {
        let value = l.trim().strip_prefix("enabled")?.trim_start();
        let value = value.strip_prefix('=')?.trim().to_lowercase();
        Some(!matches!(value.as_str(), "0" | "false" | "no" | "off"))
    };
    // The last one counts, and without any it is used.
    !text.is_empty() && text.lines().filter_map(set).next_back().unwrap_or(true)
}

/// How this copy came to the computer, in words.
pub fn how_installed() -> &'static str {
    let app = std::env::current_exe().unwrap_or_default();
    let beside = |file: &str| app.parent().is_some_and(|f| f.join(file).exists());
    if cfg!(target_os = "linux") {
        if std::env::var_os("APPIMAGE").is_some() && beside("sq.version") {
            "AppImage"
        } else if app.starts_with("/usr/bin") {
            "from the package"
        } else {
            "from the archive or built here"
        }
    } else if beside("sq.version") || beside("../Resources/sq.version") {
        "from the installer"
    } else {
        "built here"
    }
}

/// To be called first thing: does what the installer starts the app for, then
/// installs an update that was fetched earlier. Either may end the process.
/// `others_running` tells whether another copy of the app is open.
pub fn at_start(others_running: impl FnOnce() -> bool) {
    // Velopack reads the arguments as text and panics where they are not.
    if std::env::args_os().any(|a| a.to_str().is_none()) {
        return;
    }
    let Some(place) = place() else {
        return;
    };
    let mut just_installed = false;
    let mut app = VelopackApp::build()
        // It would close other copies without asking.
        .set_auto_apply_on_startup(false)
        .on_restarted(|_| just_installed = true);
    #[cfg(windows)]
    {
        app = app
            .on_after_install_fast_callback(|_| crate::sys::claim_shared_projects())
            .on_after_update_fast_callback(|_| crate::sys::claim_shared_projects())
            .on_before_uninstall_fast_callback(|_| {
                crate::sys::release_shared_projects();
                // Gigabytes nobody would find. Settings and recovered work stay.
                crate::video::proxy_cache::remove_all();
            });
    }
    if let Some(place) = place.clone() {
        app = app.set_locator(place);
    }
    app.run();
    drop(app);
    // Also after a failed attempt: then the old version goes on.
    if just_installed {
        return;
    }
    let Ok(manager) = UpdateManager::new(NoneSource {}, None, place) else {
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
    let Some(place) = place() else {
        return newest_release();
    };
    let cancelled = Arc::new(AtomicBool::new(false));
    let source = Releases {
        list: GithubSource::new(REPO, None, false),
        files: format!("{REPO}/releases/download"),
        patience: PATIENCE,
        cancelled: Arc::clone(&cancelled),
    };
    match UpdateManager::new(source, None, place) {
        Ok(manager) => in_time(PATIENCE, move || available(manager, cancelled)),
        Err(velopack::Error::NotInstalled(_)) => newest_release(),
        Err(e) => Err(e.to_string()),
    }
}

fn available(manager: UpdateManager, cancelled: Arc<AtomicBool>) -> Result<Option<Update>, String> {
    match manager.check_for_updates().map_err(|e| e.to_string())? {
        UpdateCheck::UpdateAvailable(info) => Ok(Some(Update {
            version: info.TargetFullRelease.Version.clone(),
            package: Some((manager, info)),
            cancelled,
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
            cancelled: Arc::default(),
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
    fn the_update_source_can_be_switched_off() {
        let ours = include_str!("../packaging/linux/fedora/paddlecompare.repo");
        assert!(is_on(ours));
        assert!(!is_on(&ours.replace("enabled=1", "enabled = 0")));
        assert!(!is_on(&ours.replace("enabled=1", "enabled=False")));
        assert!(is_on("[paddlecompare]\n") && !is_on(""));
        // The key the packages are checked with is where the RPM puts it.
        let key = "/etc/pki/rpm-gpg/RPM-GPG-KEY-paddlecompare";
        assert!(ours.contains(&format!("gpgkey=file://{key}")));
        let package = include_str!("../Cargo.toml");
        assert!(package.contains(key) && package.contains(SOURCE));
    }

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
        installed_with(dir, FileSource::new(dir.join("feed")))
    }

    fn installed_with(dir: &Path, source: impl UpdateSource + 'static) -> UpdateManager {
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
        UpdateManager::new(source, None, Some(locator)).expect("manager")
    }

    /// A web server that answers every request with `sends`, says that there
    /// are 11 bytes and then is silent. Hears which file was asked for.
    fn server(sends: &'static str) -> (String, mpsc::Receiver<String>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("server");
        let address = format!("http://{}", listener.local_addr().expect("address"));
        let (tx, asked) = mpsc::channel();
        thread::spawn(move || {
            let mut open = Vec::new();
            for mut c in listener.incoming().flatten() {
                let mut request = [0; 4096];
                let n = c.read(&mut request).unwrap_or(0);
                let request = String::from_utf8_lossy(&request[..n]).into_owned();
                let file = request.split(' ').nth(1).unwrap_or_default().to_owned();
                let _ = tx.send(file);
                let _ = write!(c, "HTTP/1.1 200 OK\r\nContent-Length: 11\r\n\r\n{sends}");
                open.push(c);
            }
        });
        (address, asked)
    }

    /// An update to 0.2.0 whose files come from the server at `files`.
    fn from_server(dir: &Path, files: String, patience: Duration) -> Update {
        let cancelled = Arc::new(AtomicBool::new(false));
        offer(dir, "0.2.0", "not taken from here");
        let source = Releases {
            list: FileSource::new(dir.join("feed")),
            files,
            patience,
            cancelled: Arc::clone(&cancelled),
        };
        let manager = installed_with(dir, source);
        available(manager, cancelled).expect("look").expect("news")
    }

    /// An update whose download stops half way without an end.
    #[cfg(all(feature = "ffmpeg", target_os = "linux"))] // for `app::end_to_end`
    pub fn stuck(dir: &Path) -> Update {
        from_server(dir, server("the").0, PATIENCE)
    }

    #[test]
    fn a_download_over_a_dead_connection_ends() {
        let dir = std::env::temp_dir().join(format!("rvc-download-{}", process::id()));
        let _ = fs::remove_dir_all(&dir);
        let package = dir.join("app/packages/PaddleCompare-0.2.0-test-full.nupkg");
        let long = Duration::from_secs(30);

        let (address, _asked) = server("the");
        let start = Instant::now();
        let update = from_server(&dir, address.clone(), Duration::from_millis(300));
        let why = update.fetch(|_| ()).expect_err("half a file");
        assert!(why.contains("nothing more came"), "{why}");
        assert!(!update.is_cancelled());

        let update = from_server(&dir, address, long);
        thread::scope(|s| {
            let fetch = s.spawn(|| update.fetch(|_| ()));
            thread::sleep(Duration::from_millis(300));
            assert!(!fetch.is_finished());
            update.set_cancelled(true);
            assert!(fetch.join().expect("fetch").is_err());
        });
        assert!(!package.exists() && start.elapsed() < long / 2);

        let (address, asked) = server("the new app");
        let update = from_server(&dir, address, long);
        let mut last = 0.0;
        update.fetch(|p| last = p).expect("fetch");
        assert_eq!(last, 1.0);
        assert_eq!(fs::read_to_string(&package).expect("read"), "the new app");
        assert_eq!(
            asked.recv().expect("request"),
            "/v0.2.0/PaddleCompare-0.2.0-test-full.nupkg"
        );
        let _ = fs::remove_dir_all(&dir);

        let slow = || {
            thread::sleep(Duration::from_secs(5));
            Ok(())
        };
        assert!(in_time(Duration::from_millis(50), slow).is_err());
        assert_eq!(in_time(long, || Ok(7)), Ok(7));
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
        available(manager, Arc::default())
            .expect("look")
            .expect("news")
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
        let available = |m: &UpdateManager| available(m.clone(), Arc::default()).expect("look");
        assert!(available(&manager).is_none());

        let package = offer(&dir, "0.2.0", "the new app");
        let update = available(&manager).expect("news");
        assert_eq!(update.version, "0.2.0");
        assert!(update.installs_itself());
        update
            .fetch(|p| assert!((0.0..=1.0).contains(&p)))
            .expect("fetch");
        assert_eq!(fs::read_to_string(&package).expect("read"), "the new app");

        // Damaged or tampered with on the way: refused and not kept.
        let package = offer(&dir, "0.3.0", "the bad app");
        let update = available(&manager).expect("news");
        assert!(update.fetch(|_| ()).is_err());
        assert!(!package.exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn an_appimage_updates_itself_where_its_user_may_replace_it() {
        use std::os::unix::fs::PermissionsExt;

        let dir = std::env::temp_dir().join(format!("rvc-appimage-{}", process::id()));
        let _ = fs::remove_dir_all(&dir);
        let (programs, folder) = (dir.join("mount/usr/bin"), dir.join("My apps"));
        fs::create_dir_all(&programs).expect("dir");
        fs::create_dir_all(&folder).expect("dir");
        let file = folder.join("PaddleCompare.AppImage");
        let place = || appimage::of(file.clone(), programs.clone(), dir.join("updates"));
        fs::write(&file, "").expect("app");
        // Started by another program's AppImage.
        assert!(place().is_none());
        fs::write(programs.join("UpdateNix"), "").expect("updater");
        fs::write(programs.join("sq.version"), "").expect("manifest");
        let found = place().expect("place");
        assert_eq!(found.RootAppDir, file);
        assert_eq!(found.PackagesDir, dir.join("updates"));

        // Put there by an administrator. Nothing stops root itself.
        let allow = |mode| fs::set_permissions(&folder, fs::Permissions::from_mode(mode));
        allow(0o555).expect("mode");
        // SAFETY: only asks who runs this.
        assert_eq!(place().is_some(), unsafe { libc::geteuid() } == 0);
        allow(0o755).expect("mode");
        fs::remove_file(&file).expect("remove");
        assert!(place().is_none());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_copy_from_a_package_does_not_install_updates() {
        let update = Update::from_package("0.2.0");
        assert!(!update.installs_itself());
        assert!(update.fetch(|_| ()).is_err() && update.install(Vec::new()).is_err());
    }
}

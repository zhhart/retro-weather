//! Self-update from the project's GitHub releases.
//!
//! The newest published release is read from the GitHub REST API. Each
//! release carries one archive per platform, and GitHub reports a SHA-256
//! digest for every asset; a download is installed only when its size and
//! digest match. Archives are unpacked with the tools that ship with the
//! operating system (`ditto` on macOS, `tar` on Windows 10+ and Linux).
//!
//! Installing swaps the program files (or the whole `Weather.app` on macOS)
//! in place with renames on the same volume, so a running program can be
//! replaced: the old files move into a hidden `.weather-update` folder next
//! to them and are deleted the next time the app starts. If any step fails,
//! the files already moved are put back.

use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;
use std::time::{Duration, SystemTime};

pub const REPO: &str = "zhhart/retro-weather";
const LATEST: &str = "https://api.github.com/repos/zhhart/retro-weather/releases/latest";
/// Hidden working folder next to the installed program.
const WORK: &str = ".weather-update";
/// Refuse absurd downloads (the archives are a few MB).
const MAX_ASSET: u64 = 200 << 20;
/// A lock older than this is left over from a crash and ignored.
const LOCK_STALE: Duration = Duration::from_secs(15 * 60);

// ------------------------------------------------------------------ version

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct Version(pub u32, pub u32, pub u32);

impl Version {
    /// "v1.2.3" or "1.2" -> Version. Pre-release tags ("1.2.3-beta") are not
    /// offered as updates and parse as None.
    pub fn parse(s: &str) -> Option<Version> {
        let s = s.trim().trim_start_matches(['v', 'V']);
        if s.contains(['-', '+']) {
            return None;
        }
        let mut it = s.split('.');
        let major = it.next()?.parse().ok()?;
        let minor = it.next().map_or(Some(0), |p| p.parse().ok())?;
        let patch = it.next().map_or(Some(0), |p| p.parse().ok())?;
        if it.next().is_some() {
            return None;
        }
        Some(Version(major, minor, patch))
    }
}

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.0, self.1, self.2)
    }
}

/// The running version. `WEATHER_UPDATE_PRETEND_VERSION` overrides it (for
/// testing updates against real releases).
pub fn current() -> Version {
    std::env::var("WEATHER_UPDATE_PRETEND_VERSION")
        .ok()
        .and_then(|v| Version::parse(&v))
        .or_else(|| Version::parse(env!("CARGO_PKG_VERSION")))
        .unwrap_or(Version(0, 0, 0))
}

// ------------------------------------------------------------------ release

#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub version: Version,
    pub tag: String,
    /// The release's web page (release notes).
    pub page: String,
    pub asset: String,
    pub url: String,
    pub size: u64,
    pub sha256: [u8; 32],
}

#[derive(Clone, Debug, PartialEq)]
pub enum Check {
    /// No newer release. Carries the newest published version.
    UpToDate(Version),
    Available(Release),
    /// A newer release exists but its download for this system is not
    /// attached yet (the release build takes a few minutes).
    NotReady(Version),
}

/// The end of this platform's archive name, or None where no build is
/// published.
pub fn asset_suffix() -> Option<&'static str> {
    if cfg!(target_os = "macos") {
        Some("-macOS-universal.zip")
    } else if cfg!(windows) {
        // Windows on Arm runs the x64 build.
        Some("-windows-x64.zip")
    } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        Some("-linux-x64.tar.gz")
    } else {
        None
    }
}

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(15))
        .timeout_read(Duration::from_secs(60))
        .timeout_write(Duration::from_secs(60))
        .user_agent(concat!(
            "weather/",
            env!("CARGO_PKG_VERSION"),
            " (+https://github.com/zhhart/retro-weather)"
        ))
        .try_proxy_from_env(true)
        .build()
}

fn http_error(e: ureq::Error) -> String {
    match e {
        ureq::Error::Status(403 | 429, _) => {
            "GitHub is limiting update checks right now; try again later".into()
        }
        ureq::Error::Status(code, _) => format!("GitHub answered HTTP {code}"),
        ureq::Error::Transport(t) => format!("could not reach GitHub ({t})"),
    }
}

/// Ask GitHub for the newest release.
pub fn check() -> Result<Check, String> {
    let resp = agent()
        .get(LATEST)
        .set("Accept", "application/vnd.github+json")
        .set("X-GitHub-Api-Version", "2022-11-28")
        .call()
        .map_err(http_error)?;
    let body = resp
        .into_string()
        .map_err(|e| format!("could not read GitHub's answer ({e})"))?;
    let v: serde_json::Value =
        serde_json::from_str(&body).map_err(|e| format!("unexpected answer from GitHub ({e})"))?;
    let suffix = asset_suffix().ok_or("no downloads are published for this system")?;
    parse_release(&v, current(), suffix)
}

fn parse_release(v: &serde_json::Value, current: Version, suffix: &str) -> Result<Check, String> {
    let tag = v["tag_name"].as_str().ok_or("release has no tag")?;
    if v["draft"].as_bool() == Some(true) || v["prerelease"].as_bool() == Some(true) {
        return Ok(Check::UpToDate(current));
    }
    let Some(version) = Version::parse(tag) else {
        return Ok(Check::UpToDate(current));
    };
    if version <= current {
        return Ok(Check::UpToDate(version));
    }
    let page = v["html_url"].as_str().unwrap_or_default().to_string();
    let assets = v["assets"].as_array().map(Vec::as_slice).unwrap_or(&[]);
    let asset = assets.iter().find(|a| {
        a["name"]
            .as_str()
            .is_some_and(|n| n.starts_with("Weather-") && n.ends_with(suffix))
            && a["state"].as_str().is_none_or(|s| s == "uploaded")
    });
    let Some(a) = asset else {
        return Ok(Check::NotReady(version));
    };
    let Some(sha256) = a["digest"]
        .as_str()
        .and_then(|d| d.strip_prefix("sha256:"))
        .and_then(unhex32)
    else {
        // Without a digest the download cannot be checked; wait for one.
        return Ok(Check::NotReady(version));
    };
    let url = a["browser_download_url"]
        .as_str()
        .filter(|u| u.starts_with("https://github.com/"))
        .ok_or("release download is not on github.com")?;
    Ok(Check::Available(Release {
        version,
        tag: tag.to_string(),
        page,
        asset: a["name"].as_str().unwrap_or_default().to_string(),
        url: url.to_string(),
        size: a["size"].as_u64().unwrap_or(0),
        sha256,
    }))
}

fn unhex32(s: &str) -> Option<[u8; 32]> {
    if s.len() != 64 {
        return None;
    }
    let mut out = [0u8; 32];
    for (i, b) in out.iter_mut().enumerate() {
        *b = u8::from_str_radix(s.get(i * 2..i * 2 + 2)?, 16).ok()?;
    }
    Some(out)
}

// --------------------------------------------------------------- program path

static START_EXE: OnceLock<Option<PathBuf>> = OnceLock::new();

/// Record where this program was started from. Call early in `main`: after
/// an update the running file may have been moved, and `current_exe` then
/// reports the new location on some systems.
pub fn init() {
    let _ = program_path();
}

/// The program file this process was started from. `WEATHER_UPDATE_TARGET`
/// overrides it (for testing an install into another folder).
pub fn program_path() -> Option<PathBuf> {
    START_EXE
        .get_or_init(|| {
            std::env::var_os("WEATHER_UPDATE_TARGET")
                .map(PathBuf::from)
                .or_else(|| std::env::current_exe().ok())
                // Resolve symlinks (a link in ~/bin updates the real files).
                // Not on Windows, where it adds a \\?\ prefix and the path
                // is already absolute.
                .map(|p| {
                    if cfg!(windows) {
                        p
                    } else {
                        fs::canonicalize(&p).unwrap_or(p)
                    }
                })
        })
        .clone()
}

/// What an install replaces.
#[derive(Debug, Clone, PartialEq)]
struct Plan {
    /// Folder holding the program (or the app bundle).
    dir: PathBuf,
    /// macOS: the `.app` bundle containing the program.
    bundle: Option<PathBuf>,
    exe: PathBuf,
}

fn bundle_of(exe: &Path) -> Option<PathBuf> {
    let macos = exe.parent()?;
    let contents = macos.parent()?;
    let app = contents.parent()?;
    let is_app = app
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("app"));
    (macos.file_name()? == "MacOS" && contents.file_name()? == "Contents" && is_app)
        .then(|| app.to_path_buf())
}

fn is_dev_build(exe: &Path) -> bool {
    let parts: Vec<_> = exe.components().map(|c| c.as_os_str()).collect();
    parts.iter().any(|c| *c == "target") && parts.iter().any(|c| *c == "release" || *c == "debug")
}

fn plan_for(exe: &Path, check_dev: bool) -> Result<Plan, String> {
    let s = exe.to_string_lossy();
    if s.contains("/AppTranslocation/") {
        return Err(
            "macOS is running Weather from a temporary read-only copy. Move Weather.app \
                    to the Applications folder and open it from there to enable updates."
                .into(),
        );
    }
    if check_dev && is_dev_build(exe) {
        return Err("updates are not installed into a source build (target folder)".into());
    }
    let bundle = bundle_of(exe);
    let dir = bundle
        .as_deref()
        .unwrap_or(exe)
        .parent()
        .ok_or("cannot tell which folder the program is in")?
        .to_path_buf();
    Ok(Plan {
        dir,
        bundle,
        exe: exe.to_path_buf(),
    })
}

/// Why updates cannot be installed here, if they cannot (source builds,
/// macOS app translocation, systems without a published build).
pub fn unsupported_reason() -> Option<String> {
    if asset_suffix().is_none() {
        return Some("No downloads are published for this system.".into());
    }
    let exe = program_path()?;
    let dev = std::env::var_os("WEATHER_UPDATE_TARGET").is_none();
    plan_for(&exe, dev).err().map(|e| capitalise(&e))
}

fn capitalise(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => {
            f.to_uppercase()
                .chain(c)
                .collect::<String>()
                .trim_end_matches('.')
                .to_string()
                + "."
        }
        None => String::new(),
    }
}

// ------------------------------------------------------------------ install

#[derive(Clone, Debug, PartialEq)]
pub struct Installed {
    pub version: Version,
    /// What to start to run the new version (the program, or the app bundle
    /// on macOS).
    pub relaunch: PathBuf,
}

struct Lock(PathBuf);

impl Lock {
    fn take(work: &Path) -> Result<Lock, String> {
        let p = work.join("lock");
        if let Ok(m) = fs::metadata(&p) {
            let age = m
                .modified()
                .ok()
                .and_then(|t| SystemTime::now().duration_since(t).ok())
                .unwrap_or_default();
            if age < LOCK_STALE {
                return Err("another update is already being installed".into());
            }
            let _ = fs::remove_file(&p);
        }
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&p)
            .map_err(|_| "another update is already being installed".to_string())?;
        Ok(Lock(p))
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn not_writable(dir: &Path, e: std::io::Error) -> String {
    format!(
        "cannot write to {} ({e}). Download the update from the release page instead",
        dir.display()
    )
}

/// Download, check and install `rel` over the running program.
/// `progress(done, total)` is called while downloading.
pub fn install(rel: &Release, progress: &mut dyn FnMut(u64, u64)) -> Result<Installed, String> {
    let exe = program_path().ok_or("cannot find the running program")?;
    let check_dev = std::env::var_os("WEATHER_UPDATE_TARGET").is_none();
    let plan = plan_for(&exe, check_dev)?;
    let work = plan.dir.join(WORK);
    fs::create_dir_all(&work).map_err(|e| not_writable(&plan.dir, e))?;
    let _lock = Lock::take(&work)?;

    let archive = work.join(&rel.asset);
    download(rel, &archive, progress)?;
    let staged = work.join(format!("new-{}", rel.version));
    let _ = remove_any(&staged);
    extract(&archive, &staged)?;
    let _ = fs::remove_file(&archive);

    let root = payload_root(&staged)?;
    let items = items_for(&plan, &root)?;
    let stamp = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let old = work.join(format!("old-{stamp}"));
    swap(&items, &old)?;
    let _ = remove_any(&staged);
    // Linux can delete files that are still running; macOS keeps the old
    // bundle until the next start (the running app may still read from it)
    // and Windows cannot delete a running program.
    if cfg!(target_os = "linux") {
        let _ = remove_any(&old);
        drop(_lock);
        let _ = fs::remove_dir(&work);
    }
    Ok(Installed {
        version: rel.version,
        relaunch: plan.bundle.unwrap_or(plan.exe),
    })
}

fn download(rel: &Release, to: &Path, progress: &mut dyn FnMut(u64, u64)) -> Result<(), String> {
    if rel.size > MAX_ASSET {
        return Err("the download is unexpectedly large".into());
    }
    let resp = agent().get(&rel.url).call().map_err(http_error)?;
    let total = resp
        .header("Content-Length")
        .and_then(|v| v.parse().ok())
        .unwrap_or(rel.size);
    let part = to.with_extension("part");
    let mut out = fs::File::create(&part).map_err(|e| format!("cannot save the download ({e})"))?;
    let mut reader = resp.into_reader().take(MAX_ASSET + 1);
    let mut hash = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    let mut done = 0u64;
    loop {
        let n = reader
            .read(&mut buf)
            .map_err(|e| format!("download interrupted ({e})"))?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
        out.write_all(&buf[..n])
            .map_err(|e| format!("cannot save the download ({e})"))?;
        done += n as u64;
        progress(done, total);
    }
    drop(out);
    let ok_size = rel.size == 0 || done == rel.size;
    if !ok_size || hash.finish() != rel.sha256 {
        let _ = fs::remove_file(&part);
        return Err(
            "the download did not match the release's checksum; nothing was changed".into(),
        );
    }
    fs::rename(&part, to).map_err(|e| format!("cannot save the download ({e})"))
}

fn extract(archive: &Path, to: &Path) -> Result<(), String> {
    fs::create_dir_all(to).map_err(|e| format!("cannot unpack the update ({e})"))?;
    let mut cmd = if cfg!(target_os = "macos") {
        let mut c = Command::new("/usr/bin/ditto");
        c.args(["-x", "-k"]).arg(archive).arg(to);
        c
    } else if cfg!(windows) {
        // bsdtar ships with Windows 10 (1803) and later and reads zip files.
        let root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
        let mut c = Command::new(Path::new(&root).join("System32").join("tar.exe"));
        c.arg("-xf").arg(archive).arg("-C").arg(to);
        c
    } else {
        let tar = ["/usr/bin/tar", "/bin/tar"]
            .into_iter()
            .find(|p| Path::new(p).exists())
            .unwrap_or("tar");
        let mut c = Command::new(tar);
        c.arg("--no-same-owner")
            .arg("-xzf")
            .arg(archive)
            .arg("-C")
            .arg(to);
        c
    };
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let out = cmd
        .output()
        .map_err(|e| format!("cannot run the unpacking tool ({e})"))?;
    if !out.status.success() {
        let msg = String::from_utf8_lossy(&out.stderr);
        return Err(format!("cannot unpack the update ({})", msg.trim()));
    }
    Ok(())
}

/// The folder holding the program files inside an unpacked archive: the
/// single top folder (`weather-windows-x64/`), or the archive root (macOS:
/// `Weather.app`, `weather`).
fn payload_root(staged: &Path) -> Result<PathBuf, String> {
    let entries: Vec<PathBuf> = fs::read_dir(staged)
        .map_err(|e| format!("cannot read the update ({e})"))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| !hidden(p))
        .collect();
    match entries.as_slice() {
        [one] if one.is_dir() && !is_app(one) => Ok(one.clone()),
        [] => Err("the update archive is empty".into()),
        _ => Ok(staged.to_path_buf()),
    }
}

fn hidden(p: &Path) -> bool {
    p.file_name()
        .and_then(|n| n.to_str())
        .is_none_or(|n| n.starts_with('.') || n == "__MACOSX")
}

fn is_app(p: &Path) -> bool {
    p.extension().is_some_and(|e| e.eq_ignore_ascii_case("app"))
}

fn same_name(a: &Path, b: &Path) -> bool {
    match (a.file_name(), b.file_name()) {
        (Some(x), Some(y)) if cfg!(windows) => x
            .to_string_lossy()
            .eq_ignore_ascii_case(&y.to_string_lossy()),
        (Some(x), Some(y)) => x == y,
        _ => false,
    }
}

/// Pairs of (new file, file it replaces): the running program plus any of
/// its siblings from the same release that are installed next to it.
fn items_for(plan: &Plan, root: &Path) -> Result<Vec<(PathBuf, PathBuf)>, String> {
    let mut items = Vec::new();
    let mut has_current = false;
    let mut entries: Vec<PathBuf> = fs::read_dir(root)
        .map_err(|e| format!("cannot read the update ({e})"))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| !hidden(p))
        .collect();
    entries.sort();
    for src in entries {
        let name = src.file_name().unwrap_or_default();
        if name
            .to_string_lossy()
            .to_ascii_lowercase()
            .starts_with("readme")
        {
            continue;
        }
        let dest = match (&plan.bundle, is_app(&src)) {
            (Some(b), true) => b.clone(),
            _ => plan.dir.join(name),
        };
        let current = if plan.bundle.is_some() {
            Some(&dest) == plan.bundle.as_ref()
        } else {
            same_name(&dest, &plan.exe)
        };
        let dest = if current && plan.bundle.is_none() {
            plan.exe.clone()
        } else {
            dest
        };
        has_current |= current;
        if current || fs::symlink_metadata(&dest).is_ok() {
            items.push((src, dest));
        }
    }
    if !has_current {
        let name = plan
            .bundle
            .as_deref()
            .unwrap_or(&plan.exe)
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        return Err(format!("the update does not contain {name}"));
    }
    Ok(items)
}

fn remove_any(p: &Path) -> std::io::Result<()> {
    match fs::symlink_metadata(p) {
        Ok(m) if m.is_dir() => fs::remove_dir_all(p),
        Ok(_) => fs::remove_file(p),
        Err(e) => Err(e),
    }
}

/// Move each destination into `old` and the new file into its place. On any
/// failure everything already moved is put back.
fn swap(items: &[(PathBuf, PathBuf)], old: &Path) -> Result<(), String> {
    fs::create_dir_all(old).map_err(|e| format!("cannot prepare the update ({e})"))?;
    let mut done: Vec<(PathBuf, Option<PathBuf>)> = Vec::new();
    let rollback = |done: &mut Vec<(PathBuf, Option<PathBuf>)>| {
        for (dest, backup) in done.drain(..).rev() {
            let _ = remove_any(&dest);
            if let Some(b) = backup {
                let _ = fs::rename(&b, &dest);
            }
        }
    };
    for (i, (src, dest)) in items.iter().enumerate() {
        let backup = if fs::symlink_metadata(dest).is_ok() {
            let b = old.join(format!(
                "{i}-{}",
                dest.file_name().unwrap_or_default().to_string_lossy()
            ));
            if let Err(e) = fs::rename(dest, &b) {
                rollback(&mut done);
                return Err(format!("cannot replace {} ({e})", dest.display()));
            }
            Some(b)
        } else {
            None
        };
        if let Err(e) = fs::rename(src, dest) {
            if let Some(b) = &backup {
                let _ = fs::rename(b, dest);
            }
            rollback(&mut done);
            return Err(format!("cannot replace {} ({e})", dest.display()));
        }
        done.push((dest.clone(), backup));
    }
    Ok(())
}

/// Delete what an earlier update left behind (the replaced files). Safe to
/// call at any time; does nothing while an update is being installed.
pub fn cleanup() {
    let Some(exe) = program_path() else {
        return;
    };
    let Ok(plan) = plan_for(&exe, false) else {
        return;
    };
    let work = plan.dir.join(WORK);
    if !work.exists() {
        return;
    }
    let Ok(_lock) = Lock::take(&work) else {
        return;
    };
    if let Ok(rd) = fs::read_dir(&work) {
        for e in rd.flatten() {
            if e.file_name() != "lock" {
                let _ = remove_any(&e.path());
            }
        }
    }
    drop(_lock);
    // Removes the folder only once it is empty (a running old program on
    // Windows keeps its file, and the folder, until the next start).
    let _ = fs::remove_dir(&work);
}

/// Start the installed program (after `install`) as a new process.
pub fn launch(path: &Path) -> std::io::Result<()> {
    if cfg!(target_os = "macos") && is_app(path) {
        Command::new("/usr/bin/open").arg("-n").arg(path).spawn()?;
    } else {
        Command::new(path).spawn()?;
    }
    Ok(())
}

// ------------------------------------------------------------------ SHA-256

/// FIPS 180-4 SHA-256, for checking downloads against GitHub's digests.
pub struct Sha256 {
    h: [u32; 8],
    buf: [u8; 64],
    len: usize,
    total: u64,
}

const K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

impl Default for Sha256 {
    fn default() -> Self {
        Self::new()
    }
}

impl Sha256 {
    pub fn new() -> Self {
        Sha256 {
            h: [
                0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
                0x5be0cd19,
            ],
            buf: [0; 64],
            len: 0,
            total: 0,
        }
    }

    pub fn update(&mut self, mut data: &[u8]) {
        self.total += data.len() as u64;
        if self.len > 0 {
            let n = (64 - self.len).min(data.len());
            self.buf[self.len..self.len + n].copy_from_slice(&data[..n]);
            self.len += n;
            data = &data[n..];
            if self.len == 64 {
                let b = self.buf;
                self.block(&b);
                self.len = 0;
            }
        }
        while data.len() >= 64 {
            let (blk, rest) = data.split_at(64);
            self.block(blk.try_into().unwrap());
            data = rest;
        }
        if !data.is_empty() {
            self.buf[..data.len()].copy_from_slice(data);
            self.len = data.len();
        }
    }

    pub fn finish(mut self) -> [u8; 32] {
        let bits = self.total.wrapping_mul(8);
        let mut pad = vec![0x80u8];
        let rem = (self.total as usize + 1) % 64;
        pad.resize(1 + if rem <= 56 { 56 - rem } else { 120 - rem }, 0);
        pad.extend_from_slice(&bits.to_be_bytes());
        let total = self.total;
        self.update(&pad);
        self.total = total;
        let mut out = [0u8; 32];
        for (i, w) in self.h.iter().enumerate() {
            out[i * 4..i * 4 + 4].copy_from_slice(&w.to_be_bytes());
        }
        out
    }

    fn block(&mut self, b: &[u8; 64]) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([b[i * 4], b[i * 4 + 1], b[i * 4 + 2], b[i * 4 + 3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b2, mut c, mut d, mut e, mut f, mut g, mut h] = self.h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ (!e & g);
            let t1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b2) ^ (a & c) ^ (b2 & c);
            let t2 = s0.wrapping_add(maj);
            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b2;
            b2 = a;
            a = t1.wrapping_add(t2);
        }
        for (s, v) in self.h.iter_mut().zip([a, b2, c, d, e, f, g, h]) {
            *s = s.wrapping_add(v);
        }
    }
}

// -------------------------------------------------------------------- tests

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(b: &[u8]) -> String {
        b.iter().map(|x| format!("{x:02x}")).collect()
    }

    fn sha(data: &[u8]) -> String {
        let mut h = Sha256::new();
        h.update(data);
        hex(&h.finish())
    }

    #[test]
    fn sha256_vectors() {
        assert_eq!(
            sha(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sha(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
        // A million 'a's, fed in uneven pieces.
        let mut h = Sha256::new();
        let chunk = vec![b'a'; 997];
        let mut left = 1_000_000;
        while left > 0 {
            let n = left.min(chunk.len());
            h.update(&chunk[..n]);
            left -= n;
        }
        assert_eq!(
            hex(&h.finish()),
            "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0"
        );
    }

    #[test]
    fn versions() {
        assert_eq!(Version::parse("v0.9.0"), Some(Version(0, 9, 0)));
        assert_eq!(Version::parse("1.2"), Some(Version(1, 2, 0)));
        assert_eq!(Version::parse("v1.0.0-beta"), None);
        assert_eq!(Version::parse("weather"), None);
        assert!(Version(0, 10, 0) > Version(0, 9, 3));
        assert!(Version(1, 0, 0) > Version(0, 99, 99));
    }

    fn release_json(tag: &str, digest: Option<&str>) -> serde_json::Value {
        let mut asset = serde_json::json!({
            "name": format!("Weather-{}-linux-x64.tar.gz", tag.trim_start_matches('v')),
            "state": "uploaded",
            "size": 1234,
            "browser_download_url": format!("https://github.com/zhhart/retro-weather/releases/download/{tag}/x.tar.gz"),
        });
        if let Some(d) = digest {
            asset["digest"] = d.into();
        }
        serde_json::json!({
            "tag_name": tag,
            "draft": false,
            "prerelease": false,
            "html_url": "https://github.com/zhhart/retro-weather/releases/tag/x",
            "assets": [
                {"name": "Weather-1.0.0-windows-x64.zip", "state": "uploaded"},
                asset
            ]
        })
    }

    #[test]
    fn release_parsing() {
        let d = format!("sha256:{}", "ab".repeat(32));
        let cur = Version(0, 9, 0);
        let sfx = "-linux-x64.tar.gz";
        match parse_release(&release_json("v1.0.0", Some(&d)), cur, sfx).unwrap() {
            Check::Available(r) => {
                assert_eq!(r.version, Version(1, 0, 0));
                assert_eq!(r.asset, "Weather-1.0.0-linux-x64.tar.gz");
                assert_eq!(r.size, 1234);
                assert_eq!(r.sha256, [0xab; 32]);
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(
            parse_release(&release_json("v0.9.0", Some(&d)), cur, sfx).unwrap(),
            Check::UpToDate(Version(0, 9, 0))
        );
        // No digest yet, or no asset for this platform yet: try later.
        assert_eq!(
            parse_release(&release_json("v1.0.0", None), cur, sfx).unwrap(),
            Check::NotReady(Version(1, 0, 0))
        );
        assert_eq!(
            parse_release(
                &release_json("v1.0.0", Some(&d)),
                cur,
                "-macOS-universal.zip"
            )
            .unwrap(),
            Check::NotReady(Version(1, 0, 0))
        );
        // Downloads must come from github.com.
        let mut bad = release_json("v1.0.0", Some(&d));
        bad["assets"][1]["browser_download_url"] = "https://example.com/x.tar.gz".into();
        assert!(parse_release(&bad, cur, sfx).is_err());
    }

    #[test]
    fn plans() {
        let p = plan_for(
            Path::new("/Applications/Weather.app/Contents/MacOS/weather-gui"),
            true,
        )
        .unwrap();
        assert_eq!(p.dir, Path::new("/Applications"));
        assert_eq!(
            p.bundle.as_deref(),
            Some(Path::new("/Applications/Weather.app"))
        );
        let p = plan_for(Path::new("/home/u/apps/weather/weather-gui"), true).unwrap();
        assert_eq!(p.dir, Path::new("/home/u/apps/weather"));
        assert!(p.bundle.is_none());
        assert!(plan_for(Path::new("/src/weather/target/release/weather-gui"), true).is_err());
        assert!(plan_for(
            Path::new("/private/var/folders/x/AppTranslocation/ABC/d/Weather.app/Contents/MacOS/weather-gui"),
            true
        )
        .is_err());
    }

    fn scratch(name: &str) -> PathBuf {
        let d =
            std::env::temp_dir().join(format!("weather-update-test-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn swap_replaces_siblings_and_rolls_back() {
        let d = scratch("swap");
        let inst = d.join("inst");
        let new = d.join("new").join("weather-linux-x64");
        fs::create_dir_all(&inst).unwrap();
        fs::create_dir_all(&new).unwrap();
        for f in ["weather", "weather-gui"] {
            fs::write(inst.join(f), "old").unwrap();
        }
        for f in ["weather", "weather-gui", "weather-gui-gtk", "README.txt"] {
            fs::write(new.join(f), "new").unwrap();
        }
        let plan = plan_for(&inst.join("weather-gui"), true).unwrap();
        let root = payload_root(&d.join("new")).unwrap();
        assert_eq!(root, new);
        let items = items_for(&plan, &root).unwrap();
        // weather-gui-gtk is not installed here, so it is not added.
        let names: Vec<_> = items
            .iter()
            .map(|(_, d)| d.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, ["weather", "weather-gui"]);
        swap(&items, &d.join("old")).unwrap();
        assert_eq!(fs::read_to_string(inst.join("weather-gui")).unwrap(), "new");
        assert_eq!(fs::read_to_string(inst.join("weather")).unwrap(), "new");
        assert!(!inst.join("weather-gui-gtk").exists());

        // A missing source fails part-way: the first file is put back.
        fs::write(inst.join("weather"), "keep").unwrap();
        fs::write(d.join("a"), "x").unwrap();
        let items = vec![
            (d.join("a"), inst.join("weather")),
            (d.join("missing"), inst.join("weather-gui")),
        ];
        assert!(swap(&items, &d.join("old2")).is_err());
        assert_eq!(fs::read_to_string(inst.join("weather")).unwrap(), "keep");
        assert_eq!(fs::read_to_string(inst.join("weather-gui")).unwrap(), "new");
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn bundle_items() {
        let d = scratch("bundle");
        let apps = d.join("Applications");
        let app = apps.join("My Weather.app");
        fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
        fs::write(app.join("Contents/MacOS/weather-gui"), "old").unwrap();
        let staged = d.join("staged");
        fs::create_dir_all(staged.join("Weather.app/Contents/MacOS")).unwrap();
        fs::write(staged.join("Weather.app/Contents/MacOS/weather-gui"), "new").unwrap();
        fs::write(staged.join("weather"), "cli").unwrap();
        fs::write(staged.join("README.txt"), "r").unwrap();
        let plan = plan_for(&app.join("Contents/MacOS/weather-gui"), true).unwrap();
        let root = payload_root(&staged).unwrap();
        assert_eq!(root, staged);
        let items = items_for(&plan, &root).unwrap();
        // The renamed bundle is replaced; the CLI is not installed next to it.
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].1, app);
        swap(&items, &d.join("old")).unwrap();
        assert_eq!(
            fs::read_to_string(app.join("Contents/MacOS/weather-gui")).unwrap(),
            "new"
        );
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn missing_program_is_an_error() {
        let d = scratch("missing");
        fs::create_dir_all(d.join("inst")).unwrap();
        fs::write(d.join("inst/weird-name"), "old").unwrap();
        fs::create_dir_all(d.join("new/pkg")).unwrap();
        fs::write(d.join("new/pkg/weather"), "new").unwrap();
        let plan = plan_for(&d.join("inst/weird-name"), true).unwrap();
        let root = payload_root(&d.join("new")).unwrap();
        assert!(items_for(&plan, &root).is_err());
        let _ = fs::remove_dir_all(&d);
    }
}

//! Background update checks for the desktop apps, shared by the retro and
//! native front ends. The work itself (GitHub, download, install) lives in
//! `weather::update`; this runs it on worker threads and tracks its state.

use crate::app_core::Wake;
use crate::notify::Note;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};
use weather::update::{self, Check, Installed, Release, Version};

/// First automatic check, a little after start-up.
const FIRST_CHECK: Duration = Duration::from_secs(20);
/// Then this often while the app keeps running.
const CHECK_EVERY: Duration = Duration::from_secs(6 * 3600);
/// After a failed check, or a release whose download is not attached yet.
const RETRY: Duration = Duration::from_secs(30 * 60);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum UpdateMode {
    /// Check, download and install new releases automatically.
    Auto,
    /// Check and tell me; I install from Settings.
    Notify,
    Off,
}

impl UpdateMode {
    pub const ALL: [UpdateMode; 3] = [UpdateMode::Auto, UpdateMode::Notify, UpdateMode::Off];
    pub fn id(self) -> &'static str {
        match self {
            UpdateMode::Auto => "auto",
            UpdateMode::Notify => "notify",
            UpdateMode::Off => "off",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            UpdateMode::Auto => "Install automatically",
            UpdateMode::Notify => "Notify me only",
            UpdateMode::Off => "Don't check",
        }
    }
    pub fn parse(s: &str) -> UpdateMode {
        match s {
            "notify" => UpdateMode::Notify,
            "off" => UpdateMode::Off,
            _ => UpdateMode::Auto,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum State {
    /// Not checked yet.
    Idle,
    Checking,
    UpToDate(Instant),
    NotReady(Version),
    Available(Release),
    Downloading {
        release: Release,
        pct: u32,
    },
    Installed(Installed),
    Failed {
        msg: String,
        release: Option<Release>,
    },
}

enum Msg {
    Checked(Result<Check, String>),
    Progress(u32),
    Done(Result<Installed, String>),
}

/// What the Settings page shows.
pub struct View {
    pub status: String,
    pub can_check: bool,
    pub can_install: bool,
    pub can_restart: bool,
    /// Release notes page for the newest release, when known.
    pub notes: Option<String>,
}

pub struct Updater {
    pub state: State,
    rx: Option<Receiver<Msg>>,
    next_check: Instant,
    /// Install as soon as the running check finds a release.
    install_found: bool,
    /// Last check was automatic (notify about what it finds).
    automatic: bool,
    cleaned: bool,
    /// Versions already announced, so a repeated check stays quiet.
    told: Vec<(Version, &'static str)>,
    unsupported: Option<String>,
    wake: Wake,
}

impl Updater {
    pub fn new(wake: Wake) -> Self {
        Updater {
            state: State::Idle,
            rx: None,
            next_check: Instant::now() + FIRST_CHECK,
            install_found: false,
            automatic: false,
            cleaned: false,
            told: Vec::new(),
            unsupported: update::unsupported_reason(),
            wake,
        }
    }

    pub fn busy(&self) -> bool {
        matches!(self.state, State::Checking | State::Downloading { .. })
    }

    fn installed(&self) -> bool {
        matches!(self.state, State::Installed(_))
    }

    fn found(&self) -> Option<&Release> {
        match &self.state {
            State::Available(r) => Some(r),
            State::Failed { release, .. } => release.as_ref(),
            _ => None,
        }
    }

    /// Check now (from Settings). Installs what it finds when `install`.
    pub fn check_now(&mut self, install: bool) {
        if !self.busy() && !self.installed() {
            self.start_check(install, false);
        }
    }

    pub fn install_now(&mut self) {
        if self.busy() || self.unsupported.is_some() {
            return;
        }
        if let Some(r) = self.found().cloned() {
            self.automatic = false;
            self.start_install(r);
        }
    }

    /// Start the newly installed version and quit this one.
    pub fn restart_path(&self) -> Option<PathBuf> {
        match &self.state {
            State::Installed(i) => Some(i.relaunch.clone()),
            _ => None,
        }
    }

    fn start_check(&mut self, install: bool, automatic: bool) {
        let (tx, rx) = channel();
        let wake = self.wake.clone();
        let clean = !self.cleaned;
        self.cleaned = true;
        std::thread::spawn(move || {
            if clean {
                // Files replaced by an earlier update.
                update::cleanup();
            }
            let _ = tx.send(Msg::Checked(update::check()));
            wake();
        });
        self.rx = Some(rx);
        self.state = State::Checking;
        self.install_found = install && self.unsupported.is_none();
        self.automatic = automatic;
        self.next_check = Instant::now() + CHECK_EVERY;
    }

    fn start_install(&mut self, r: Release) {
        let (tx, rx) = channel();
        let wake = self.wake.clone();
        let rel = r.clone();
        std::thread::spawn(move || {
            let mut last = u32::MAX;
            let res = update::install(&rel, &mut |done, total| {
                let pct = (done * 100).checked_div(total).unwrap_or(0) as u32;
                if pct != last {
                    last = pct;
                    let _ = tx.send(Msg::Progress(pct));
                    wake();
                }
            });
            let _ = tx.send(Msg::Done(res));
            wake();
        });
        self.rx = Some(rx);
        self.state = State::Downloading { release: r, pct: 0 };
    }

    /// Collect results and start scheduled checks. Returns whether the state
    /// changed, and a notification to show.
    pub fn tick(&mut self, mode: UpdateMode) -> (bool, Option<Note>) {
        let mut changed = false;
        let mut note = None;
        while let Some(msg) = self.rx.as_ref().and_then(|rx| rx.try_recv().ok()) {
            changed = true;
            match msg {
                Msg::Checked(res) => {
                    self.rx = None;
                    match res {
                        Ok(Check::Available(r)) if self.install_found => self.start_install(r),
                        Ok(Check::Available(r)) => {
                            if self.automatic {
                                note = self.tell(
                                    r.version,
                                    "available",
                                    format!("Weather {} is available", r.version),
                                    "Open Settings to install it.".into(),
                                );
                            }
                            self.state = State::Available(r);
                        }
                        Ok(Check::UpToDate(_)) => self.state = State::UpToDate(Instant::now()),
                        Ok(Check::NotReady(v)) => {
                            self.state = State::NotReady(v);
                            self.next_check = Instant::now() + RETRY;
                        }
                        Err(msg) => {
                            self.state = State::Failed { msg, release: None };
                            self.next_check = Instant::now() + RETRY;
                        }
                    }
                }
                Msg::Progress(p) => {
                    if let State::Downloading { pct, .. } = &mut self.state {
                        *pct = p;
                    }
                }
                Msg::Done(res) => {
                    self.rx = None;
                    let release = match &self.state {
                        State::Downloading { release, .. } => Some(release.clone()),
                        _ => None,
                    };
                    match res {
                        Ok(inst) => {
                            note = self.tell(
                                inst.version,
                                "installed",
                                format!("Weather {} is installed", inst.version),
                                "Restart Weather to start using the new version.".into(),
                            );
                            self.state = State::Installed(inst);
                        }
                        Err(msg) => {
                            if let Some(r) = &release {
                                note = self.tell(
                                    r.version,
                                    "failed",
                                    format!("Weather {} could not be installed", r.version),
                                    capital(&msg),
                                );
                            }
                            self.state = State::Failed { msg, release };
                        }
                    }
                }
            }
        }
        if mode != UpdateMode::Off
            && !self.busy()
            && !self.installed()
            && Instant::now() >= self.next_check
        {
            self.start_check(mode == UpdateMode::Auto, true);
            changed = true;
        }
        (changed, note)
    }

    /// A notification, once per version and kind.
    fn tell(
        &mut self,
        v: Version,
        kind: &'static str,
        title: String,
        body: String,
    ) -> Option<Note> {
        if self.told.contains(&(v, kind)) {
            return None;
        }
        self.told.push((v, kind));
        Some(Note {
            title,
            body,
            severe: false,
            is_alert: false,
            event: None,
            update: true,
        })
    }

    pub fn view(&self, mode: UpdateMode) -> View {
        let cur = update::current();
        let status = match &self.state {
            State::Idle if mode == UpdateMode::Off => format!("This is Weather {cur}."),
            State::Idle => format!("This is Weather {cur}. It will check for updates shortly."),
            State::Checking => "Checking for updates…".into(),
            State::UpToDate(at) => format!("Weather {cur} is up to date (checked {}).", ago(*at)),
            State::NotReady(v) => format!(
                "Weather {v} has been released. Its download for this computer isn't ready yet; \
                 Weather will try again soon."
            ),
            State::Available(r) => format!("Weather {} is available (this is {cur}).", r.version),
            State::Downloading { release, pct } => {
                format!(
                    "Downloading and installing Weather {}… {pct}%",
                    release.version
                )
            }
            State::Installed(i) => format!(
                "Weather {} is installed. Restart Weather to start using it.",
                i.version
            ),
            State::Failed { msg, .. } => format!("Update failed: {}", capital(msg)),
        };
        let status = match (&self.unsupported, &self.state) {
            (Some(why), State::Available(_) | State::Idle | State::UpToDate(_)) => {
                format!("{status} {why}")
            }
            _ => status,
        };
        let notes = match &self.state {
            State::Available(r) | State::Downloading { release: r, .. } => Some(r.page.clone()),
            State::Failed {
                release: Some(r), ..
            } => Some(r.page.clone()),
            State::NotReady(v) | State::Installed(Installed { version: v, .. }) => Some(format!(
                "https://github.com/{}/releases/tag/v{v}",
                update::REPO
            )),
            _ => None,
        };
        View {
            status,
            can_check: !self.busy() && !self.installed(),
            can_install: !self.busy() && self.unsupported.is_none() && self.found().is_some(),
            can_restart: self.installed(),
            notes,
        }
    }
}

fn capital(s: &str) -> String {
    let mut c = s.chars();
    let mut out: String = match c.next() {
        Some(f) => f.to_uppercase().chain(c).collect(),
        None => return String::new(),
    };
    if !out.ends_with('.') {
        out.push('.');
    }
    out
}

fn ago(t: Instant) -> String {
    let m = t.elapsed().as_secs() / 60;
    match m {
        0 => "just now".into(),
        1 => "1 minute ago".into(),
        2..=59 => format!("{m} minutes ago"),
        60..=119 => "1 hour ago".into(),
        _ => format!("{} hours ago", m / 60),
    }
}

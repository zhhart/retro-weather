//! Notifications: deciding when to notify, built-in themed pop-ups, native OS
//! notifications, and sounds (custom files or synthesised theme defaults).

use crate::draw::{self, text, Caption};
use crate::settings::Settings;
use crate::theme::{hex, mix, rgba, Style, Theme};
use crate::views::Data;
use eframe::egui::{self, Align2, Color32, Id, Order, Pos2, Rect, Sense, Stroke, Vec2};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use weather::api::at;
use weather::util;

#[derive(Clone, Debug)]
pub struct Note {
    pub title: String,
    pub body: String,
    pub severe: bool,
    /// Clicking opens the Alerts tab.
    pub is_alert: bool,
    /// Clicking opens the Natural Events tab (with this event selected
    /// unless empty).
    pub event: Option<String>,
    /// Clicking opens the update settings.
    pub update: bool,
}

// ------------------------------------------------------------------- rules

/// Remembers what has already been announced so each event notifies once.
#[derive(Default)]
pub struct Watcher {
    seen_alerts: HashSet<String>,
    last_rain: HashMap<String, Instant>,
    freeze_day: HashMap<String, String>,
    uv_day: HashMap<String, String>,
}

impl Watcher {
    pub fn check(&mut self, d: &Data, s: &Settings) -> Vec<Note> {
        let mut out = Vec::new();
        let f = &d.f;
        let loc = format!("{:.2},{:.2}", d.loc.lat, d.loc.lon);
        let place = d
            .loc
            .name
            .split(',')
            .next()
            .unwrap_or("")
            .trim()
            .to_string();
        let today = f.current.time.get(0..10).unwrap_or("").to_string();

        if s.notify_alerts {
            for a in d.alert_list() {
                let key =
                    a.id.clone()
                        .unwrap_or_else(|| format!("{}|{:?}", a.event, a.expires));
                if !self.seen_alerts.insert(key) {
                    continue;
                }
                let until = a
                    .ends
                    .as_ref()
                    .or(a.expires.as_ref())
                    .map(|t| format!(" until {}", util::fmt_datetime(t, d.imperial)))
                    .unwrap_or_default();
                let severe = matches!(a.severity.as_deref(), Some("Severe" | "Extreme"));
                out.push(Note {
                    title: format!("{} for {place}", a.event),
                    body: format!("In effect{until}. Click for details and safety advice."),
                    severe,
                    is_alert: true,
                    event: None,
                    update: false,
                });
            }
        }

        if s.notify_rain {
            let raining_now = f.current.precipitation.unwrap_or(0.0) > 0.0;
            let cooled = self
                .last_rain
                .get(&loc)
                .map(|t| t.elapsed() > Duration::from_secs(6 * 3600))
                .unwrap_or(true);
            if !raining_now && cooled {
                let start = f.hourly_start();
                for k in 1..=s.rain_hours as usize {
                    let i = start + k;
                    let prob = at(&f.hourly.precipitation_probability, i).unwrap_or(0.0);
                    let code = at(&f.hourly.weather_code, i).map(|c| c as i32).unwrap_or(0);
                    let wet = code >= 51 || at(&f.hourly.precipitation, i).unwrap_or(0.0) > 0.0;
                    if prob >= s.rain_threshold as f64 && wet {
                        let snow = matches!(code, 71..=77 | 85 | 86);
                        let when = f
                            .hourly
                            .time
                            .get(i)
                            .map(|t| util::fmt_hour(t, d.imperial).trim().to_string())
                            .unwrap_or_default();
                        out.push(Note {
                            title: format!(
                                "{} likely soon in {place}",
                                if snow { "Snow" } else { "Rain" }
                            ),
                            body: format!(
                                "{prob:.0}% chance around {when}: {}.",
                                util::wmo(Some(code as f64)).0.to_lowercase()
                            ),
                            severe: false,
                            is_alert: false,
                            event: None,
                            update: false,
                        });
                        self.last_rain.insert(loc.clone(), Instant::now());
                        break;
                    }
                }
            }
        }

        if s.notify_freeze && self.freeze_day.get(&loc) != Some(&today) {
            let to_c = |v: f64| {
                if d.imperial {
                    (v - 32.0) * 5.0 / 9.0
                } else {
                    v
                }
            };
            let now_c = f.current.temperature_2m.map(to_c).unwrap_or(10.0);
            let start = f.hourly_start();
            let low = (start..start + 12)
                .filter_map(|i| at(&f.hourly.temperature_2m, i))
                .fold(f64::MAX, f64::min);
            if now_c > 0.0 && low < f64::MAX && to_c(low) <= 0.0 {
                out.push(Note {
                    title: format!("Freezing temperatures tonight in {place}"),
                    body: format!(
                        "Low near {}{} in the next 12 hours. Protect plants, pets and pipes.",
                        views_temp(low),
                        if d.imperial { "F" } else { "C" }
                    ),
                    severe: false,
                    is_alert: false,
                    event: None,
                    update: false,
                });
                self.freeze_day.insert(loc.clone(), today.clone());
            }
        }

        if s.notify_uv && self.uv_day.get(&loc) != Some(&today) {
            let di = f.today_index();
            let hour: u32 = f
                .current
                .time
                .get(11..13)
                .and_then(|h| h.parse().ok())
                .unwrap_or(12);
            if let Some(uv) = at(&f.daily.uv_index_max, di) {
                if uv >= 8.0 && hour < 15 {
                    out.push(Note {
                        title: format!("Very high UV today in {place}"),
                        body: format!("UV index up to {uv:.0} ({}). Use shade, a hat and sunscreen around midday.", util::uv_category(uv)),
                        severe: false,
                        is_alert: false,
                        event: None,
                        update: false,
                    });
                    self.uv_day.insert(loc.clone(), today.clone());
                }
            }
        }
        out
    }
}

fn views_temp(v: f64) -> String {
    crate::views::temp(Some(v))
}

// ------------------------------------------------------------ native toasts

pub fn native_description() -> &'static str {
    if cfg!(windows) {
        "System notifications appear in the Windows notification centre (shown as coming from Windows PowerShell)."
    } else if cfg!(target_os = "macos") {
        "System notifications appear in macOS Notification Center (shown as coming from Script Editor)."
    } else {
        "System notifications use your desktop's notification service via notify-send."
    }
}

/// Show a notification through the operating system. Returns immediately.
pub fn send_native(title: &str, body: &str, severe: bool) -> Result<(), String> {
    use std::process::{Command, Stdio};
    let mut cmd;
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // Built-in WinRT toast API; text passed via environment to avoid quoting issues.
        const SCRIPT: &str = "[Windows.UI.Notifications.ToastNotificationManager, Windows.UI.Notifications, ContentType = WindowsRuntime] | Out-Null;\
            $t = [Windows.UI.Notifications.ToastNotificationManager]::GetTemplateContent([Windows.UI.Notifications.ToastTemplateType]::ToastText02);\
            $x = $t.GetElementsByTagName('text');\
            $x.Item(0).AppendChild($t.CreateTextNode($env:WX_TITLE)) | Out-Null;\
            $x.Item(1).AppendChild($t.CreateTextNode($env:WX_BODY)) | Out-Null;\
            $n = [Windows.UI.Notifications.ToastNotification]::new($t);\
            [Windows.UI.Notifications.ToastNotificationManager]::CreateToastNotifier('{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\\WindowsPowerShell\\v1.0\\powershell.exe').Show($n)";
        cmd = Command::new("powershell");
        cmd.args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-WindowStyle",
            "Hidden",
            "-Command",
            SCRIPT,
        ])
        .env("WX_TITLE", title)
        .env("WX_BODY", body)
        .creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        let _ = severe;
    }
    #[cfg(target_os = "macos")]
    {
        cmd = Command::new("osascript");
        cmd.args([
            "-e",
            "on run argv",
            "-e",
            "display notification (item 2 of argv) with title (item 1 of argv)",
            "-e",
            "end run",
            title,
            body,
        ]);
        let _ = severe;
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        cmd = Command::new("notify-send");
        cmd.args([
            "-a",
            "Weather",
            "-u",
            if severe { "critical" } else { "normal" },
            "-i",
            "weather-showers-scattered",
            "--",
            title,
            body,
        ]);
    }
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    match cmd.spawn() {
        Ok(mut child) => {
            // Reap the child in the background so it doesn't linger as a zombie.
            std::thread::spawn(move || {
                let _ = child.wait();
            });
            Ok(())
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Err(if cfg!(windows) {
            "System notifications unavailable: PowerShell was not found".to_string()
        } else if cfg!(target_os = "macos") {
            "System notifications unavailable: osascript was not found".to_string()
        } else {
            "System notifications unavailable: install notify-send (libnotify)".to_string()
        }),
        Err(e) => Err(format!("System notifications unavailable ({e})")),
    }
}

// ------------------------------------------------------------------- sound

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SoundKind {
    Alert = 0,
    Info = 1,
}

static PLAYING: AtomicBool = AtomicBool::new(false);
static LAST_ERROR: Mutex<Option<String>> = Mutex::new(None);

pub fn last_sound_error() -> Option<String> {
    LAST_ERROR.lock().ok().and_then(|e| e.clone())
}

fn set_error(e: Option<String>) {
    if let Ok(mut g) = LAST_ERROR.lock() {
        *g = e;
    }
}

pub fn default_sound_name(style: Style) -> fn(SoundKind) -> &'static str {
    match style {
        Style::Xp => |k| {
            if k == SoundKind::Alert {
                "glassy three-note chime"
            } else {
                "soft two-note chime"
            }
        },
        Style::Classic => |k| {
            if k == SoundKind::Alert {
                "classic PC chord"
            } else {
                "classic PC ding"
            }
        },
        Style::Broadcast => |k| {
            if k == SoundKind::Alert {
                "news-bulletin brass stinger"
            } else {
                "smooth-jazz electric piano"
            }
        },
        Style::Aero => |k| {
            if k == SoundKind::Alert {
                "airy descending glass notes"
            } else {
                "soft rising glass sparkle"
            }
        },
    }
}

/// Play a notification sound on a background thread.
pub fn play(kind: SoundKind, style: Style, custom: Option<String>, volume: f32) {
    if PLAYING.swap(true, Ordering::SeqCst) {
        return; // one sound at a time
    }
    std::thread::spawn(move || {
        let result = (|| -> Result<(), String> {
            use rodio::{buffer::SamplesBuffer, Decoder, OutputStream, Sink, Source};
            let (_stream, handle) =
                OutputStream::try_default().map_err(|e| format!("no audio output device ({e})"))?;
            let sink = Sink::try_new(&handle).map_err(|e| e.to_string())?;
            sink.set_volume(volume.clamp(0.0, 1.0));
            let mut err = None;
            match custom.filter(|p| !p.trim().is_empty()) {
                Some(path) => {
                    let decoded = std::fs::File::open(path.trim())
                        .map_err(|e| format!("cannot open {}: {e}", path.trim()))
                        .and_then(|f| {
                            Decoder::new(std::io::BufReader::new(f))
                                .map_err(|e| format!("cannot decode {}: {e}", path.trim()))
                        });
                    match decoded {
                        Ok(src) => sink.append(src.take_duration(Duration::from_secs(15))),
                        Err(e) => {
                            err = Some(e);
                            sink.append(SamplesBuffer::new(1, SR, synth(kind, style)));
                        }
                    }
                }
                None => sink.append(SamplesBuffer::new(1, SR, synth(kind, style))),
            }
            sink.sleep_until_end();
            match err {
                Some(e) => Err(e),
                None => Ok(()),
            }
        })();
        set_error(result.err());
        PLAYING.store(false, Ordering::SeqCst);
    });
}

const SR: u32 = 44_100;

fn add(buf: &mut Vec<f32>, at_s: f32, src: &[f32]) {
    let o = (at_s * SR as f32) as usize;
    if buf.len() < o + src.len() {
        buf.resize(o + src.len(), 0.0);
    }
    for (i, s) in src.iter().enumerate() {
        buf[o + i] += s;
    }
}

fn gen(dur: f32, f: impl Fn(f32) -> f32) -> Vec<f32> {
    let n = (dur * SR as f32) as usize;
    (0..n)
        .map(|i| {
            let t = i as f32 / SR as f32;
            // 4 ms attack ramp to avoid clicks
            f(t) * (t / 0.004).min(1.0)
        })
        .collect()
}

use std::f32::consts::TAU;

/// Bell / glass chime: inharmonic partials with individual decays.
fn bell(freq: f32, dur: f32, amp: f32) -> Vec<f32> {
    let partials = [
        (1.0, 1.0, 1.0),
        (2.0, 0.45, 0.6),
        (2.76, 0.3, 0.4),
        (5.4, 0.15, 0.2),
        (8.93, 0.06, 0.12),
    ];
    gen(dur, |t| {
        amp * partials
            .iter()
            .map(|(r, a, d)| a * (TAU * freq * r * t).sin() * (-t / (0.9 * d)).exp())
            .sum::<f32>()
    })
}

/// Airy "glass" tone: sine with a soft attack, gentle shimmer and long decay.
fn glass(freq: f32, dur: f32, amp: f32) -> Vec<f32> {
    gen(dur, |t| {
        let attack = (t / 0.025).min(1.0);
        let shimmer = 1.0 + 0.15 * (TAU * 6.0 * t).sin();
        let v = (TAU * freq * t).sin()
            + 0.3 * (TAU * freq * 2.0 * t).sin() * (-t / 0.25).exp()
            + 0.12 * (TAU * freq * 3.01 * t).sin() * shimmer * (-t / 0.4).exp();
        amp * attack * v * (-t / 0.55).exp()
    })
}

/// Band-limited soft square wave (odd harmonics), like an early PC sound card.
fn square(freq: f32, dur: f32, decay: f32, amp: f32) -> Vec<f32> {
    gen(dur, |t| {
        let w: f32 = [1.0f32, 3.0, 5.0, 7.0, 9.0, 11.0]
            .iter()
            .filter(|k| freq * **k < 16_000.0)
            .map(|k| (TAU * freq * k * t).sin() / k)
            .sum();
        amp * w * (-t / decay).exp()
    })
}

/// Two-operator FM electric piano.
fn epiano(freq: f32, dur: f32, amp: f32) -> Vec<f32> {
    gen(dur, |t| {
        let index = 1.8 * (-t / 0.35).exp() + 0.2;
        let m = (TAU * freq * t).sin();
        let body = (TAU * freq * t + index * m).sin() * (-t / 1.1).exp();
        let tine = (TAU * freq * 7.0 * t).sin() * 0.08 * (-t / 0.08).exp();
        amp * (body + tine)
    })
}

/// Brass-like tone: sawtooth partials with a slow attack and vibrato.
fn brass(freq: f32, dur: f32, amp: f32) -> Vec<f32> {
    gen(dur, |t| {
        let vib = 1.0 + 0.004 * (TAU * 5.5 * t).sin() * (t / 0.3).min(1.0);
        let swell = (t / 0.03).min(1.0)
            * if t > dur - 0.12 {
                ((dur - t) / 0.12).max(0.0)
            } else {
                1.0
            };
        let s: f32 = (1..=8)
            .map(|k| {
                (TAU * freq * vib * k as f32 * t).sin() / k as f32 * if k > 4 { 0.6 } else { 1.0 }
            })
            .sum();
        amp * s * swell
    })
}

/// Original sounds generated for each theme style.
pub fn synth(kind: SoundKind, style: Style) -> Vec<f32> {
    let mut b = Vec::new();
    match (style, kind) {
        (Style::Xp, SoundKind::Info) => {
            add(&mut b, 0.0, &bell(784.0, 1.2, 0.5));
            add(&mut b, 0.13, &bell(1174.7, 1.4, 0.45));
        }
        (Style::Xp, SoundKind::Alert) => {
            add(&mut b, 0.0, &bell(1046.5, 1.0, 0.5));
            add(&mut b, 0.16, &bell(784.0, 1.0, 0.5));
            add(&mut b, 0.32, &bell(659.3, 1.6, 0.55));
            add(&mut b, 0.32, &bell(329.6, 1.6, 0.25));
        }
        (Style::Classic, SoundKind::Info) => {
            add(&mut b, 0.0, &square(880.0, 0.12, 0.06, 0.35));
            add(&mut b, 0.09, &square(1318.5, 0.35, 0.12, 0.35));
        }
        (Style::Classic, SoundKind::Alert) => {
            for (i, f) in [523.25, 659.25, 783.99, 1046.5].iter().enumerate() {
                add(&mut b, i as f32 * 0.012, &square(*f, 0.9, 0.3, 0.22));
            }
        }
        (Style::Aero, SoundKind::Info) => {
            // Soft rising notes with an echo tail.
            for (i, f) in [659.25, 987.77, 1318.5].iter().enumerate() {
                let n = glass(*f, 1.6, 0.35);
                add(&mut b, i as f32 * 0.09, &n);
                add(
                    &mut b,
                    i as f32 * 0.09 + 0.22,
                    &n.iter().map(|x| x * 0.3).collect::<Vec<_>>(),
                );
            }
        }
        (Style::Aero, SoundKind::Alert) => {
            for (i, f) in [1174.7, 880.0, 698.46, 587.33].iter().enumerate() {
                let n = glass(*f, 1.4, 0.4);
                add(&mut b, i as f32 * 0.14, &n);
                add(
                    &mut b,
                    i as f32 * 0.14 + 0.28,
                    &n.iter().map(|x| x * 0.25).collect::<Vec<_>>(),
                );
            }
            add(&mut b, 0.0, &glass(293.66, 1.8, 0.2));
        }
        (Style::Broadcast, SoundKind::Info) => {
            for (i, f) in [261.63, 329.63, 392.0, 493.88, 587.33].iter().enumerate() {
                add(&mut b, i as f32 * 0.075, &epiano(*f, 2.0, 0.3));
            }
            add(&mut b, 0.0, &epiano(130.81, 2.2, 0.25));
        }
        (Style::Broadcast, SoundKind::Alert) => {
            for (i, f) in [392.0, 523.25, 659.25].iter().enumerate() {
                add(&mut b, i as f32 * 0.13, &brass(*f, 0.14, 0.18));
            }
            add(&mut b, 0.39, &brass(783.99, 0.75, 0.2));
            add(&mut b, 0.39, &brass(392.0, 0.75, 0.12));
            // timpani-like low thump
            add(
                &mut b,
                0.39,
                &gen(0.8, |t| 0.5 * (TAU * 98.0 * t).sin() * (-t / 0.18).exp()),
            );
        }
    }
    // Normalise and fade out.
    let peak = b.iter().fold(0.0f32, |m, s| m.max(s.abs())).max(1e-6);
    let n = b.len();
    let fade = (SR as f32 * 0.05) as usize;
    for (i, s) in b.iter_mut().enumerate() {
        *s = *s / peak * 0.8;
        if i + fade > n {
            *s *= (n - i) as f32 / fade as f32;
        }
    }
    b
}

// ------------------------------------------------------- built-in pop-ups

struct Toast {
    note: Note,
    born: f64,
    id: u64,
}

#[derive(Default)]
pub struct Toasts {
    items: Vec<Toast>,
    next: u64,
}

pub enum ToastClick {
    OpenAlerts,
    OpenUpdates,
    OpenEvent(String),
}

impl Toasts {
    pub fn push(&mut self, note: Note, now: f64) {
        self.next += 1;
        self.items.push(Toast {
            note,
            born: now,
            id: self.next,
        });
        if self.items.len() > 4 {
            self.items.remove(0);
        }
    }

    pub fn is_active(&self) -> bool {
        !self.items.is_empty()
    }

    /// Draw pop-ups stacked in `area` (bottom-anchored). Returns a click action.
    /// `from_top` stacks pop-ups downward from the top (used while a dialog is open).
    /// `from_top` stacks pop-ups downward from the top; `passive` makes them
    /// click-through (used while a dialog is open).
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        th: &Theme,
        area: Rect,
        now: f64,
        from_top: bool,
        passive: bool,
    ) -> Option<ToastClick> {
        let life = |t: &Toast| if t.note.severe { 14.0 } else { 9.0 };
        self.items.retain(|t| now - t.born < life(t));
        let mut action = None;
        let mut dismiss = Vec::new();
        let mut y = if from_top {
            area.top() + 8.0
        } else {
            area.bottom() - 8.0
        };
        for t in self.items.iter().rev() {
            let age = (now - t.born) as f32;
            let remaining = life(t) as f32 - age;
            let slide = 1.0 - (1.0 - (age / 0.25).min(1.0)).powi(3);
            let alpha = (remaining / 0.6).clamp(0.0, 1.0) * slide.max(0.05);
            let size = match th.style {
                Style::Broadcast if from_top => Vec2::new(430.0, 66.0),
                Style::Broadcast => Vec2::new((area.width() - 16.0).min(640.0), 66.0),
                _ => Vec2::new(330.0, 98.0),
            };
            let x = match th.style {
                Style::Broadcast if !from_top => area.left() + 8.0,
                _ => area.right() - size.x - 8.0,
            };
            let r = if from_top {
                let r = Rect::from_min_size(Pos2::new(x, y - (1.0 - slide) * 40.0), size);
                y += size.y + 8.0;
                r
            } else {
                let r = Rect::from_min_size(Pos2::new(x, y - size.y + (1.0 - slide) * 40.0), size);
                y -= size.y + 8.0;
                r
            };
            let area_id = Id::new(("toast", t.id));
            // Keep pop-ups above dialogs and menus even after those were clicked.
            ctx.move_to_top(egui::LayerId::new(Order::Foreground, area_id));
            egui::Area::new(area_id)
                .order(Order::Foreground)
                .fixed_pos(r.min)
                .interactable(!passive)
                .show(ctx, |ui| {
                    ui.multiply_opacity(alpha);
                    let (rr, resp) = ui.allocate_exact_size(size, Sense::click());
                    let close_r = paint_toast(ui, rr, th, &t.note);
                    if passive {
                        return; // click-through while a dialog is open
                    }
                    let close = ui.interact(close_r, Id::new(("toast-x", t.id)), Sense::click());
                    if close.clicked() {
                        dismiss.push(t.id);
                    } else if resp.clicked() {
                        dismiss.push(t.id);
                        if t.note.update {
                            action = Some(ToastClick::OpenUpdates);
                        } else if t.note.is_alert {
                            action = Some(ToastClick::OpenAlerts);
                        } else if let Some(id) = &t.note.event {
                            action = Some(ToastClick::OpenEvent(id.clone()));
                        }
                    }
                    if resp.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                });
        }
        self.items.retain(|t| !dismiss.contains(&t.id));
        if !self.items.is_empty() {
            ctx.request_repaint();
        }
        action
    }
}

/// Growl-style dark panel (Aqua/Leopard) or Notification Center banner (Yosemite and later).
fn mac_toast(
    ui: &mut egui::Ui,
    p: &egui::Painter,
    r: Rect,
    th: &Theme,
    n: &Note,
    m: crate::theme::Mac,
) -> Rect {
    use crate::theme::Mac;
    let hovered = ui.rect_contains_pointer(r);
    let x = Rect::from_center_size(r.left_top() + Vec2::new(10.0, 10.0), Vec2::splat(16.0));
    let warn = n.is_alert || n.severe;
    let tw = r.width() - 60.0;
    if matches!(m, Mac::Aqua | Mac::Leopard) {
        p.rect_filled(r, draw::cr(10.0), rgba(0x000000, 195));
        p.rect_stroke(
            r,
            draw::cr(10.0),
            Stroke::new(1.0_f32, rgba(0xFFFFFF, 50)),
            egui::StrokeKind::Inside,
        );
        if warn {
            draw::warning_icon(p, Pos2::new(r.left() + 26.0, r.center().y), 26.0);
        } else {
            draw::weather_icon(
                p,
                Pos2::new(r.left() + 26.0, r.center().y),
                34.0,
                Some(2.0),
                true,
            );
        }
        text(
            p,
            Pos2::new(r.left() + 50.0, r.top() + 14.0),
            Align2::LEFT_TOP,
            &draw::fit(p, &n.title, 12.5, true, tw),
            12.5,
            Color32::WHITE,
            true,
            None,
        );
        let g = p.layout(n.body.clone(), draw::font(12.0, false), hex(0xE6E6E6), tw);
        let gpos = Pos2::new(r.left() + 50.0, r.top() + 34.0);
        p.with_clip_rect(Rect::from_min_max(gpos, r.max - Vec2::new(4.0, 4.0)))
            .galley(gpos, g, hex(0xE6E6E6));
        if hovered {
            p.circle_filled(x.center(), 8.0, Color32::WHITE);
            text(
                p,
                x.center(),
                Align2::CENTER_CENTER,
                "×",
                13.0,
                Color32::BLACK,
                true,
                None,
            );
        }
    } else {
        let rad = if m == Mac::BigSur { 14.0 } else { 6.0 };
        p.rect_filled(
            r.translate(Vec2::new(0.0, 4.0)),
            draw::cr(rad + 2.0),
            rgba(0x000000, 40),
        );
        p.rect_filled(r, draw::cr(rad), rgba(0xF6F6F6, 248));
        p.rect_stroke(
            r,
            draw::cr(rad),
            Stroke::new(1.0_f32, rgba(0x000000, 40)),
            egui::StrokeKind::Inside,
        );
        draw::weather_icon(
            p,
            Pos2::new(r.left() + 24.0, r.top() + 24.0),
            30.0,
            Some(2.0),
            true,
        );
        text(
            p,
            Pos2::new(r.left() + 48.0, r.top() + 12.0),
            Align2::LEFT_TOP,
            "WEATHER",
            10.5,
            hex(0x8E8E93),
            true,
            None,
        );
        text(
            p,
            Pos2::new(r.right() - 12.0, r.top() + 12.0),
            Align2::RIGHT_TOP,
            "now",
            10.5,
            hex(0x8E8E93),
            false,
            None,
        );
        let title_col = if warn { hex(0xC62828) } else { Color32::BLACK };
        text(
            p,
            Pos2::new(r.left() + 48.0, r.top() + 28.0),
            Align2::LEFT_TOP,
            &draw::fit(p, &n.title, 12.5, true, tw),
            12.5,
            title_col,
            true,
            None,
        );
        let g = p.layout(n.body.clone(), draw::font(12.0, false), hex(0x3A3A3C), tw);
        let gpos = Pos2::new(r.left() + 48.0, r.top() + 46.0);
        p.with_clip_rect(Rect::from_min_max(gpos, r.max - Vec2::new(4.0, 4.0)))
            .galley(gpos, g, hex(0x3A3A3C));
        if hovered {
            p.circle_filled(x.center(), 8.0, hex(0xD4D4D8));
            text(
                p,
                x.center(),
                Align2::CENTER_CENTER,
                "×",
                13.0,
                hex(0x3A3A3C),
                true,
                None,
            );
        }
    }
    let _ = th;
    x
}

/// Paints one pop-up; returns the rect of its close button.
fn paint_toast(ui: &mut egui::Ui, r: Rect, th: &Theme, n: &Note) -> Rect {
    let p = ui.painter().clone();
    if let Some(m) = th.mac.filter(|m| *m != crate::theme::Mac::Platinum) {
        return mac_toast(ui, &p, r, th, n, m);
    }
    let icon = |p: &egui::Painter, c: Pos2| {
        if n.is_alert || n.severe {
            draw::warning_icon(p, c, 26.0)
        } else {
            draw::info_icon(p, c, 11.0)
        }
    };
    match th.style {
        Style::Aero => {
            // Windows 7-style notification balloon: white glass panel, no title bar.
            p.rect_filled(
                r.translate(Vec2::new(0.0, 3.0)),
                draw::cr(8.0),
                rgba(0x000000, 45),
            );
            draw::rgrad(&p, r, 6.0, &[(0.0, hex(0xFFFFFF)), (1.0, hex(0xE9EDF4))]);
            p.rect_stroke(
                r,
                draw::cr(6.0),
                Stroke::new(1.0_f32, hex(0x767676)),
                egui::StrokeKind::Inside,
            );
            draw::weather_icon(
                &p,
                Pos2::new(r.left() + 16.0, r.top() + 15.0),
                16.0,
                Some(2.0),
                true,
            );
            text(
                &p,
                Pos2::new(r.left() + 28.0, r.top() + 15.0),
                Align2::LEFT_CENTER,
                "Weather",
                11.5,
                hex(0x5A6779),
                false,
                None,
            );
            icon(&p, Pos2::new(r.left() + 24.0, r.top() + 52.0));
            let tx = r.left() + 48.0;
            let tw = r.width() - 58.0;
            text(
                &p,
                Pos2::new(tx, r.top() + 30.0),
                Align2::LEFT_TOP,
                &draw::fit(&p, &n.title, 12.5, true, tw),
                12.5,
                hex(0x1E395B),
                true,
                None,
            );
            let g = p.layout(n.body.clone(), draw::font(12.0, false), hex(0x202020), tw);
            let gpos = Pos2::new(tx, r.top() + 49.0);
            p.with_clip_rect(Rect::from_min_max(gpos, r.max - Vec2::new(4.0, 4.0)))
                .galley(gpos, g, hex(0x202020));
            let x = Rect::from_center_size(
                Pos2::new(r.right() - 14.0, r.top() + 14.0),
                Vec2::splat(14.0),
            );
            let hov = ui.rect_contains_pointer(x);
            if hov {
                draw::aero_highlight(&p, x.expand(2.0));
            }
            let s = 3.5;
            for (a, b) in [
                (Vec2::new(-s, -s), Vec2::new(s, s)),
                (Vec2::new(s, -s), Vec2::new(-s, s)),
            ] {
                p.line_segment(
                    [x.center() + a, x.center() + b],
                    Stroke::new(1.5_f32, hex(0x5A6779)),
                );
            }
            x
        }
        Style::Broadcast => {
            p.rect_filled(
                r.translate(Vec2::new(3.0, 4.0)),
                draw::cr(6.0),
                rgba(0x000000, 90),
            );
            let label_w = 150.0;
            let lab = Rect::from_min_size(r.min, Vec2::new(label_w, r.height()));
            let body = Rect::from_min_max(Pos2::new(lab.right(), r.top()), r.max);
            let lc = if n.severe || n.is_alert {
                [0xF05A4A, 0xC8231A, 0x8E1009]
            } else {
                [0xFFCB5C, 0xF79A1E, 0xD96A00]
            };
            draw::vgrad(
                &p,
                lab,
                [6.0, 0.0, 0.0, 6.0],
                &[(0.0, hex(lc[0])), (0.5, hex(lc[1])), (1.0, hex(lc[2]))],
            );
            draw::vgrad(&p, body, [0.0, 6.0, 6.0, 0.0], &th.group_body);
            let gl = Rect::from_min_max(
                r.min + Vec2::new(1.0, 1.0),
                Pos2::new(r.right() - 1.0, r.top() + r.height() * 0.4),
            );
            draw::vgrad(
                &p,
                gl,
                [6.0, 6.0, 0.0, 0.0],
                &[(0.0, rgba(0xFFFFFF, 70)), (1.0, rgba(0xFFFFFF, 0))],
            );
            p.rect_stroke(
                r,
                draw::cr(6.0),
                Stroke::new(1.0_f32, th.hot),
                egui::StrokeKind::Inside,
            );
            let tag = if n.severe || n.is_alert {
                "WEATHER ALERT"
            } else {
                "WEATHER UPDATE"
            };
            text(
                &p,
                lab.center(),
                Align2::CENTER_CENTER,
                tag,
                14.0,
                Color32::WHITE,
                true,
                th.shadow,
            );
            let tx = body.left() + 14.0;
            text(
                &p,
                Pos2::new(tx, body.top() + 20.0),
                Align2::LEFT_CENTER,
                &draw::fit(&p, &n.title, 15.0, true, body.width() - 50.0),
                15.0,
                th.accent,
                true,
                th.shadow,
            );
            text(
                &p,
                Pos2::new(tx, body.top() + 44.0),
                Align2::LEFT_CENTER,
                &draw::fit(&p, &n.body, 12.5, false, body.width() - 30.0),
                12.5,
                Color32::WHITE,
                false,
                th.shadow,
            );
            let x = Rect::from_center_size(
                Pos2::new(r.right() - 14.0, r.top() + 14.0),
                Vec2::splat(16.0),
            );
            text(
                &p,
                x.center(),
                Align2::CENTER_CENTER,
                "×",
                16.0,
                Color32::WHITE,
                true,
                th.shadow,
            );
            x
        }
        _ => {
            let classic = th.style == Style::Classic;
            p.rect_filled(
                r.translate(Vec2::new(3.0, 4.0)),
                draw::cr(if classic { 0.0 } else { 6.0 }),
                rgba(0x000000, 70),
            );
            let head_h = if classic { 20.0 } else { 24.0 };
            let (head, body) = if classic {
                p.rect_filled(r, 0, th.face);
                draw::bevel(&p, r, true, th);
                let h = Rect::from_min_size(
                    r.min + Vec2::splat(3.0),
                    Vec2::new(r.width() - 6.0, head_h - 2.0),
                );
                draw::vgrad(&p, h, [0.0; 4], &th.title);
                (
                    h,
                    Rect::from_min_max(
                        Pos2::new(r.left() + 3.0, h.bottom()),
                        r.max - Vec2::splat(3.0),
                    ),
                )
            } else {
                draw::vgrad(
                    &p,
                    r,
                    [6.0, 6.0, 0.0, 0.0],
                    &[(0.0, th.frame), (1.0, th.frame)],
                );
                let h = Rect::from_min_size(r.min, Vec2::new(r.width(), head_h));
                draw::vgrad(&p, h, [6.0, 6.0, 0.0, 0.0], &th.title);
                let b = Rect::from_min_max(
                    Pos2::new(r.left() + 2.0, h.bottom()),
                    r.max - Vec2::splat(2.0),
                );
                draw::vgrad(
                    &p,
                    b,
                    [0.0; 4],
                    &[(0.0, Color32::WHITE), (1.0, th.card[1].1)],
                );
                (h, b)
            };
            draw::weather_icon(
                &p,
                Pos2::new(head.left() + 12.0, head.center().y),
                16.0,
                Some(2.0),
                true,
            );
            let shadow = if classic || th.id == "xp-silver" {
                None
            } else {
                Some(mix(th.title_mid(), Color32::BLACK, 0.45))
            };
            text(
                &p,
                Pos2::new(head.left() + 24.0, head.center().y),
                Align2::LEFT_CENTER,
                "Weather",
                12.0,
                th.title_text,
                true,
                shadow,
            );
            let cs = if classic {
                Vec2::new(16.0, 14.0)
            } else {
                Vec2::splat(18.0)
            };
            let x = Rect::from_min_size(
                Pos2::new(head.right() - cs.x - 4.0, head.center().y - cs.y / 2.0),
                cs,
            );
            draw::caption_button(
                ui,
                x,
                Id::new(("toast-cap", n.title.as_str(), n.body.len())),
                Caption::Close,
                th,
            );
            icon(&p, Pos2::new(body.left() + 24.0, body.top() + 26.0));
            let tx = body.left() + 46.0;
            let tw = body.width() - 54.0;
            text(
                &p,
                Pos2::new(tx, body.top() + 10.0),
                Align2::LEFT_TOP,
                &draw::fit(&p, &n.title, 12.5, true, tw),
                12.5,
                Color32::BLACK,
                true,
                None,
            );
            let g = p.layout(n.body.clone(), draw::font(12.0, false), hex(0x202020), tw);
            let gpos = Pos2::new(tx, body.top() + 30.0);
            let pc = p.with_clip_rect(Rect::from_min_max(gpos, body.max - Vec2::new(4.0, 4.0)));
            pc.galley(gpos, g, hex(0x202020));
            if n.is_alert || n.event.is_some() {
                text(
                    &p,
                    Pos2::new(body.right() - 8.0, body.bottom() - 6.0),
                    Align2::RIGHT_BOTTOM,
                    "Click for details",
                    11.0,
                    hex(0x0046D5),
                    false,
                    None,
                );
            }
            x
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_data(alert_ids: &[&str]) -> Data {
        let json = r#"{
            "latitude": 30.27, "longitude": -97.74, "timezone": "America/Chicago", "utc_offset_seconds": -21600,
            "current": {"time": "2026-11-25T13:00", "temperature_2m": 40.0, "precipitation": 0.0, "is_day": 1},
            "hourly": {
                "time": ["2026-11-25T13:00","2026-11-25T14:00","2026-11-25T15:00","2026-11-25T16:00"],
                "temperature_2m": [40.0, 36.0, 33.0, 30.0],
                "precipitation_probability": [10, 80, 90, 90],
                "precipitation": [0.0, 0.05, 0.1, 0.1],
                "weather_code": [3, 61, 63, 63]
            },
            "daily": {"time": ["2026-11-25"], "uv_index_max": [9.0]}
        }"#;
        let f: weather::api::Forecast = serde_json::from_str(json).unwrap();
        let alerts = alert_ids
            .iter()
            .map(|id| {
                serde_json::from_value(serde_json::json!({"id": id, "event": "Freeze Warning", "severity": "Moderate"})).unwrap()
            })
            .collect();
        Data {
            loc: weather::location::Location {
                name: "Austin, Texas".into(),
                lat: 30.27,
                lon: -97.74,
                country_code: Some("US".into()),
            },
            imperial: true,
            f,
            aq: Err("n/a".into()),
            alerts: Some(Ok(alerts)),
            fetched_unix: 0.0,
        }
    }

    #[test]
    fn rules_fire_once_per_event() {
        let s = Settings {
            notify_uv: true,
            ..Settings::default()
        };
        let mut w = Watcher::default();
        let first = w.check(&sample_data(&["a1"]), &s);
        let titles: Vec<&str> = first.iter().map(|n| n.title.as_str()).collect();
        assert!(
            titles.iter().any(|t| t.starts_with("Freeze Warning")),
            "{titles:?}"
        );
        assert!(
            titles.iter().any(|t| t.starts_with("Rain likely")),
            "{titles:?}"
        );
        assert!(
            titles
                .iter()
                .any(|t| t.starts_with("Freezing temperatures")),
            "{titles:?}"
        );
        assert!(
            titles.iter().any(|t| t.starts_with("Very high UV")),
            "{titles:?}"
        );
        // Same data again: nothing new.
        assert!(w.check(&sample_data(&["a1"]), &s).is_empty());
        // A new alert ID notifies; the old one does not.
        let third = w.check(&sample_data(&["a1", "a2"]), &s);
        assert_eq!(third.len(), 1);
        assert!(third[0].is_alert);
    }

    #[test]
    fn rules_respect_settings() {
        let s = Settings {
            notify_alerts: false,
            notify_rain: false,
            notify_freeze: false,
            notify_uv: false,
            ..Settings::default()
        };
        assert!(Watcher::default()
            .check(&sample_data(&["a1"]), &s)
            .is_empty());
        // 95% threshold is above the 90% forecast, so no rain note.
        let s = Settings {
            notify_alerts: false,
            notify_freeze: false,
            rain_threshold: 95,
            ..Settings::default()
        };
        assert!(Watcher::default().check(&sample_data(&[]), &s).is_empty());
    }

    #[test]
    fn synthesised_sounds_are_valid() {
        for style in [Style::Xp, Style::Aero, Style::Classic, Style::Broadcast] {
            for kind in [SoundKind::Alert, SoundKind::Info] {
                let s = synth(kind, style);
                let secs = s.len() as f32 / SR as f32;
                assert!(
                    (0.3..3.0).contains(&secs),
                    "{style:?} {kind:?} length {secs}"
                );
                assert!(s.iter().all(|x| x.is_finite() && x.abs() <= 0.81));
                let peak = s.iter().fold(0.0f32, |m, x| m.max(x.abs()));
                assert!(peak > 0.7, "{style:?} {kind:?} too quiet");
            }
        }
    }
}

/// Write the built-in theme sounds as 16-bit WAV files (for previewing).
pub fn export_sounds(dir: &std::path::Path) -> std::io::Result<Vec<std::path::PathBuf>> {
    std::fs::create_dir_all(dir)?;
    let mut out = Vec::new();
    for (style, sname) in [
        (Style::Xp, "xp"),
        (Style::Aero, "vista7"),
        (Style::Classic, "classic95"),
        (Style::Broadcast, "broadcast"),
    ] {
        for (kind, kname) in [
            (SoundKind::Alert, "alert"),
            (SoundKind::Info, "notification"),
        ] {
            let samples = synth(kind, style);
            let path = dir.join(format!("{sname}-{kname}.wav"));
            let data: Vec<u8> = samples
                .iter()
                .flat_map(|s| ((s.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes())
                .collect();
            let mut w = Vec::with_capacity(44 + data.len());
            w.extend_from_slice(b"RIFF");
            w.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
            w.extend_from_slice(b"WAVEfmt ");
            w.extend_from_slice(&16u32.to_le_bytes());
            w.extend_from_slice(&1u16.to_le_bytes()); // PCM
            w.extend_from_slice(&1u16.to_le_bytes()); // mono
            w.extend_from_slice(&SR.to_le_bytes());
            w.extend_from_slice(&(SR * 2).to_le_bytes());
            w.extend_from_slice(&2u16.to_le_bytes());
            w.extend_from_slice(&16u16.to_le_bytes());
            w.extend_from_slice(b"data");
            w.extend_from_slice(&(data.len() as u32).to_le_bytes());
            w.extend_from_slice(&data);
            std::fs::write(&path, w)?;
            out.push(path);
        }
    }
    Ok(out)
}

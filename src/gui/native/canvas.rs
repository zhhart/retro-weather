//! Headless egui surfaces: run existing painting code (map, scenes, charts,
//! icons) off-screen and return the result as a bitmap for a native view.

use super::raster::Raster;
use super::ui::Image;
use eframe::egui::{
    self, Color32, Context, Event, Modifiers, PointerButton, Pos2, RawInput, Rect, Ui, Vec2,
    ViewportId,
};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

static NEXT_IMAGE: AtomicU64 = AtomicU64::new(1);

pub fn image_id() -> u64 {
    NEXT_IMAGE.fetch_add(1, Ordering::Relaxed)
}

/// Pointer input from a native view, in points relative to the view.
#[derive(Clone, Copy, Debug)]
pub enum Input {
    Move(Pos2),
    Down(Pos2),
    Up(Pos2),
    /// Wheel / trackpad scroll in points (positive y scrolls content down).
    Scroll(Vec2),
    /// Pinch zoom factor (1.0 = none).
    Zoom(f32),
    Leave,
}

pub struct Surface {
    ctx: Context,
    raster: Raster,
    events: Vec<Event>,
    start: Instant,
    repaint: Arc<AtomicBool>,
    next_due: Option<Instant>,
    last: Option<(Vec2, f32)>,
    pub cursor: egui::CursorIcon,
}

impl Default for Surface {
    fn default() -> Self {
        Self::new()
    }
}

/// The OS interface font (regular, bold) as files, when found.
fn system_font_files() -> Option<(Vec<u8>, Option<Vec<u8>>, u32, u32)> {
    #[cfg(windows)]
    {
        let r = std::fs::read("C:\\Windows\\Fonts\\segoeui.ttf").ok()?;
        let b = std::fs::read("C:\\Windows\\Fonts\\segoeuib.ttf").ok();
        Some((r, b, 0, 0))
    }
    #[cfg(target_os = "macos")]
    {
        // Helvetica Neue: face 0 regular, face 1 bold.
        let r = std::fs::read("/System/Library/Fonts/HelveticaNeue.ttc").ok()?;
        let faces = if r.len() >= 12 && &r[0..4] == b"ttcf" {
            u32::from_be_bytes([r[8], r[9], r[10], r[11]])
        } else {
            1
        };
        Some((r, None, 0, if faces >= 2 { 1 } else { 0 }))
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let find = |pat: &str| {
            std::process::Command::new("fc-match")
                .args(["-f", "%{file}", pat])
                .output()
                .ok()
                .and_then(|o| String::from_utf8(o.stdout).ok())
                .filter(|p| p.ends_with(".ttf") || p.ends_with(".otf"))
        };
        let reg = find("sans-serif")?;
        let bold = find("sans-serif:bold").filter(|b| *b != reg);
        let r = std::fs::read(&reg).ok()?;
        let b = bold.and_then(|b| std::fs::read(b).ok());
        Some((r, b, 0, 0))
    }
}

/// Fonts for painted content: the OS interface font when available, plus the
/// "bold" family the shared painting code uses.
fn fonts() -> egui::FontDefinitions {
    use egui::{FontData, FontDefinitions, FontFamily};
    static FONTS: std::sync::OnceLock<FontDefinitions> = std::sync::OnceLock::new();
    FONTS
        .get_or_init(|| {
            let mut f = FontDefinitions::default();
            let mut bold_family: Vec<String> = Vec::new();
            if let Some((reg, bold, ri, bi)) = system_font_files() {
                let mut rd = FontData::from_owned(reg.clone());
                rd.index = ri;
                f.font_data.insert("sys".into(), Arc::new(rd));
                f.families
                    .entry(FontFamily::Proportional)
                    .or_default()
                    .insert(0, "sys".into());
                let mut bd = match bold {
                    Some(b) => FontData::from_owned(b),
                    None => FontData::from_owned(reg),
                };
                bd.index = bi;
                f.font_data.insert("sys-bold".into(), Arc::new(bd));
                bold_family.push("sys-bold".into());
            }
            bold_family.extend(
                f.families
                    .get(&FontFamily::Proportional)
                    .cloned()
                    .unwrap_or_default(),
            );
            f.families
                .insert(FontFamily::Name("bold".into()), bold_family);
            f
        })
        .clone()
}

impl Surface {
    pub fn new() -> Surface {
        let ctx = Context::default();
        ctx.set_fonts(fonts());
        ctx.set_zoom_factor(1.0);
        let repaint = Arc::new(AtomicBool::new(true));
        let flag = repaint.clone();
        ctx.set_request_repaint_callback(move |info| {
            // Delayed requests are timed by `next_due`.
            if info.delay < Duration::from_millis(10) {
                flag.store(true, Ordering::Relaxed);
            }
        });
        Surface {
            ctx,
            raster: Raster::default(),
            events: Vec::new(),
            start: Instant::now(),
            repaint,
            next_due: None,
            last: None,
            cursor: egui::CursorIcon::Default,
        }
    }

    pub fn ctx(&self) -> &Context {
        &self.ctx
    }

    pub fn input(&mut self, i: Input) {
        let m = Modifiers::NONE;
        let ev = match i {
            Input::Move(p) => Event::PointerMoved(p),
            Input::Down(p) => Event::PointerButton {
                pos: p,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: m,
            },
            Input::Up(p) => Event::PointerButton {
                pos: p,
                button: PointerButton::Primary,
                pressed: false,
                modifiers: m,
            },
            Input::Scroll(d) => Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: d,
                modifiers: m,
            },
            Input::Zoom(f) => Event::Zoom(f),
            Input::Leave => Event::PointerGone,
        };
        self.events.push(ev);
        self.repaint.store(true, Ordering::Relaxed);
    }

    /// True when the content asked to be repainted (input, animation, a
    /// finished download).
    pub fn wants_frame(&self) -> bool {
        self.repaint.load(Ordering::Relaxed)
            || !self.events.is_empty()
            || self.next_due.is_some_and(|t| Instant::now() >= t)
    }

    /// Mark the surface as needing a new frame (data changed).
    pub fn invalidate(&self) {
        self.repaint.store(true, Ordering::Relaxed);
    }

    /// Paint `size` points at `scale` pixels per point. `bg` fills the
    /// background first (None leaves it transparent).
    pub fn render(
        &mut self,
        size: Vec2,
        scale: f32,
        bg: Option<Color32>,
        draw: impl FnOnce(&mut Ui, Rect),
    ) -> Image {
        let size = Vec2::new(size.x.max(1.0).round(), size.y.max(1.0).round());
        self.repaint.store(false, Ordering::Relaxed);
        self.last = Some((size, scale));
        let mut raw = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
            time: Some(self.start.elapsed().as_secs_f64()),
            focused: true,
            events: std::mem::take(&mut self.events),
            ..Default::default()
        };
        if let Some(vp) = raw.viewports.get_mut(&ViewportId::ROOT) {
            vp.native_pixels_per_point = Some(scale);
        }
        let mut draw = Some(draw);
        let out = self.ctx.run(raw, |ctx| {
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ctx, |ui| {
                    let r = ui.max_rect();
                    if let Some(c) = bg {
                        ui.painter().rect_filled(r, 0.0, c);
                    }
                    if let Some(f) = draw.take() {
                        f(ui, r);
                    }
                });
        });
        self.cursor = out.platform_output.cursor_icon;
        self.next_due = out
            .viewport_output
            .get(&ViewportId::ROOT)
            .map(|v| v.repaint_delay)
            .filter(|d| *d < Duration::from_secs(3600))
            .map(|d| Instant::now() + d);
        let ppp = out.pixels_per_point;
        let prims = self.ctx.tessellate(out.shapes, ppp);
        self.raster.apply(&out.textures_delta);
        let w = (size.x * scale).round() as usize;
        let h = (size.y * scale).round() as usize;
        let rgba = self.raster.paint(&prims, ppp, w, h);
        Image {
            id: image_id(),
            w: w as u32,
            h: h as u32,
            scale,
            rgba: Rc::new(rgba),
        }
    }
}

/// Small cached bitmaps (weather icons, event icons, glyphs).
#[derive(Default)]
pub struct IconCache {
    surface: Option<Surface>,
    cache: HashMap<String, Image>,
}

impl IconCache {
    pub fn clear(&mut self) {
        self.cache.clear();
    }

    /// Render (or reuse) an icon `size` points square.
    pub fn get(
        &mut self,
        key: &str,
        size: f32,
        scale: f32,
        paint: impl FnOnce(&egui::Painter, Rect),
    ) -> Image {
        let k = format!("{key}@{size}x{scale}");
        if let Some(i) = self.cache.get(&k) {
            return i.clone();
        }
        let s = self.surface.get_or_insert_with(Surface::new);
        let img = s.render(Vec2::splat(size), scale, None, |ui, r| {
            paint(ui.painter(), r);
        });
        if self.cache.len() > 400 {
            self.cache.clear();
        }
        self.cache.insert(k, img.clone());
        img
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_scene_and_text() {
        let mut s = Surface::new();
        let img = s.render(Vec2::new(600.0, 200.0), 2.0, None, |ui, r| {
            crate::scene::show(
                ui,
                r,
                crate::theme::Scene::FrontYard,
                None,
                3.0,
                false,
                Color32::TRANSPARENT,
                None,
            );
            ui.painter().text(
                r.center(),
                egui::Align2::CENTER_CENTER,
                "Hello, weather",
                egui::FontId::proportional(24.0),
                Color32::WHITE,
            );
        });
        assert_eq!((img.w, img.h), (1200, 400));
        let lit = img.rgba.chunks_exact(4).filter(|p| p[3] > 0).count();
        assert!(lit > 1200 * 400 / 2, "scene should cover the canvas");
        if let Ok(dir) = std::env::var("WEATHER_RENDER_DIR") {
            super::super::raster::write_png(
                &std::path::Path::new(&dir).join("scene.png"),
                img.w as usize,
                img.h as usize,
                &img.rgba,
            )
            .unwrap();
        }
    }

    /// Every theme has a description and a preview that fills its space.
    #[test]
    fn previews_every_theme() {
        use crate::{preview, theme};
        use weather::units::Units;
        let mut themes = theme::all();
        themes.extend(theme::for_platform(true));
        themes.push(theme::system(true, Color32::from_rgb(0x2F, 0x7C, 0xF6)));
        for (i, th) in themes.iter().enumerate() {
            assert!(theme::describe(th.id).len() > 40, "{}", th.id);
            let opts = preview::Options {
                mac: th.mac.is_some(),
                units: if i % 2 == 0 {
                    Units::IMPERIAL
                } else {
                    Units::METRIC
                },
                clock12: i % 2 == 0,
            };
            let before = crate::icons::style();
            let img = Surface::new().render(Vec2::new(600.0, 330.0), 1.0, None, |ui, r| {
                let r = r.shrink(6.0);
                preview::window(ui, r.with_max_y(250.0), th, &opts);
                preview::icon_strip(ui, r.with_min_y(258.0), th);
            });
            assert!(before == crate::icons::style(), "icon set restored");
            let lit = img.rgba.chunks_exact(4).filter(|p| p[3] > 200).count();
            assert!(lit > 600 * 330 * 85 / 100, "{} left gaps", th.id);
            if let Ok(dir) = std::env::var("WEATHER_RENDER_DIR") {
                super::super::raster::write_png(
                    &std::path::Path::new(&dir).join(format!("preview-{i:02}-{}.png", th.id)),
                    img.w as usize,
                    img.h as usize,
                    &img.rgba,
                )
                .unwrap();
            }
        }
    }
}

#[cfg(test)]
mod bench {
    use super::*;

    #[test]
    #[ignore]
    fn scene_frame_time() {
        let mut s = Surface::new();
        let size = Vec2::new(820.0, 200.0);
        let t0 = Instant::now();
        let mut tess = Duration::ZERO;
        for k in 0..20 {
            let t = k as f32 * 0.1;
            let ts = Instant::now();
            let _ = s.ctx.run(RawInput::default(), |_| {});
            tess += ts.elapsed();
            s.render(size, 1.0, None, |ui, r| {
                crate::scene::show(
                    ui,
                    r,
                    crate::theme::Scene::FrontYard,
                    None,
                    t,
                    false,
                    Color32::TRANSPARENT,
                    None,
                );
            });
        }
        eprintln!(
            "avg frame {:?} (empty run {:?})",
            t0.elapsed() / 20,
            tess / 20
        );
    }
}

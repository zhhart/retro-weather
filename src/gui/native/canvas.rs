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

impl Surface {
    pub fn new() -> Surface {
        let ctx = Context::default();
        ctx.set_zoom_factor(1.0);
        let repaint = Arc::new(AtomicBool::new(true));
        let flag = repaint.clone();
        ctx.set_request_repaint_callback(move |info| {
            if info.delay < Duration::from_millis(500) {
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
}

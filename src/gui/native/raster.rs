//! A small software rasterizer for egui meshes.
//!
//! Native front ends reuse the custom-painted parts of the app (holiday
//! scenes, the map, charts, weather icons) by running egui headless and
//! turning its triangles into a premultiplied RGBA bitmap that a native
//! image view can show. Colours are blended in gamma space, which matches
//! what egui's own GL painter does on a non-sRGB framebuffer.

use eframe::egui::epaint::{ClippedPrimitive, Primitive, Vertex};
use eframe::egui::{Color32, TextureFilter, TextureId, TexturesDelta};
use std::collections::HashMap;

struct Tex {
    w: usize,
    h: usize,
    px: Vec<Color32>,
    linear: bool,
}

impl Tex {
    #[inline]
    fn texel(&self, x: i32, y: i32) -> [f32; 4] {
        let x = x.clamp(0, self.w as i32 - 1) as usize;
        let y = y.clamp(0, self.h as i32 - 1) as usize;
        let c = self.px[y * self.w + x];
        [c.r() as f32, c.g() as f32, c.b() as f32, c.a() as f32]
    }

    /// Sample at normalised coordinates, 0..255 premultiplied channels.
    #[inline]
    fn sample(&self, u: f32, v: f32) -> [f32; 4] {
        let fx = u * self.w as f32 - 0.5;
        let fy = v * self.h as f32 - 0.5;
        if !self.linear {
            return self.texel((fx + 0.5).floor() as i32, (fy + 0.5).floor() as i32);
        }
        let x0 = fx.floor();
        let y0 = fy.floor();
        let tx = fx - x0;
        let ty = fy - y0;
        let (x0, y0) = (x0 as i32, y0 as i32);
        let a = self.texel(x0, y0);
        let b = self.texel(x0 + 1, y0);
        let c = self.texel(x0, y0 + 1);
        let d = self.texel(x0 + 1, y0 + 1);
        let mut o = [0.0; 4];
        for i in 0..4 {
            let top = a[i] + (b[i] - a[i]) * tx;
            let bot = c[i] + (d[i] - c[i]) * tx;
            o[i] = top + (bot - top) * ty;
        }
        o
    }
}

#[derive(Default)]
pub struct Raster {
    textures: HashMap<TextureId, Tex>,
}

impl Raster {
    /// Apply texture uploads and frees from an egui frame.
    pub fn apply(&mut self, delta: &TexturesDelta) {
        use eframe::egui::ImageData;
        for (id, d) in &delta.set {
            let (w, h, px): (usize, usize, Vec<Color32>) = match &d.image {
                ImageData::Color(img) => (img.size[0], img.size[1], img.pixels.clone()),
                ImageData::Font(f) => (f.size[0], f.size[1], f.srgba_pixels(None).collect()),
            };
            let linear = d.options.magnification == TextureFilter::Linear;
            match d.pos {
                None => {
                    self.textures.insert(*id, Tex { w, h, px, linear });
                }
                Some([x0, y0]) => {
                    if let Some(t) = self.textures.get_mut(id) {
                        for y in 0..h {
                            let ty = y0 + y;
                            if ty >= t.h {
                                break;
                            }
                            for x in 0..w {
                                let tx = x0 + x;
                                if tx < t.w {
                                    t.px[ty * t.w + tx] = px[y * w + x];
                                }
                            }
                        }
                    }
                }
            }
        }
        for id in &delta.free {
            self.textures.remove(id);
        }
    }

    /// Rasterize primitives into a `w` x `h` premultiplied RGBA buffer.
    pub fn paint(&self, prims: &[ClippedPrimitive], ppp: f32, w: usize, h: usize) -> Vec<u8> {
        let mut buf = vec![0u8; w * h * 4];
        for cp in prims {
            let Primitive::Mesh(mesh) = &cp.primitive else {
                continue;
            };
            let Some(tex) = self.textures.get(&mesh.texture_id) else {
                continue;
            };
            let clip = [
                ((cp.clip_rect.min.x * ppp).floor().max(0.0)) as i32,
                ((cp.clip_rect.min.y * ppp).floor().max(0.0)) as i32,
                ((cp.clip_rect.max.x * ppp).ceil().min(w as f32)) as i32,
                ((cp.clip_rect.max.y * ppp).ceil().min(h as f32)) as i32,
            ];
            if clip[0] >= clip[2] || clip[1] >= clip[3] {
                continue;
            }
            for tri in mesh.indices.chunks_exact(3) {
                let v = [
                    &mesh.vertices[tri[0] as usize],
                    &mesh.vertices[tri[1] as usize],
                    &mesh.vertices[tri[2] as usize],
                ];
                triangle(&mut buf, w, clip, ppp, v, tex);
            }
        }
        buf
    }
}

#[inline]
fn rgba(c: Color32) -> [f32; 4] {
    [c.r() as f32, c.g() as f32, c.b() as f32, c.a() as f32]
}

fn triangle(buf: &mut [u8], w: usize, clip: [i32; 4], ppp: f32, v: [&Vertex; 3], tex: &Tex) {
    let p = [
        (v[0].pos.x * ppp, v[0].pos.y * ppp),
        (v[1].pos.x * ppp, v[1].pos.y * ppp),
        (v[2].pos.x * ppp, v[2].pos.y * ppp),
    ];
    let area = (p[1].0 - p[0].0) * (p[2].1 - p[0].1) - (p[1].1 - p[0].1) * (p[2].0 - p[0].0);
    if area.abs() < 1e-6 {
        return;
    }
    // Order the vertices so the signed area is positive.
    let (i1, i2) = if area > 0.0 { (1, 2) } else { (2, 1) };
    let area = area.abs();
    let (a, b, c) = (p[0], p[i1], p[i2]);
    let (va, vb, vc) = (v[0], v[i1], v[i2]);

    let minx = (a.0.min(b.0).min(c.0).floor() as i32).max(clip[0]);
    let maxx = (a.0.max(b.0).max(c.0).ceil() as i32).min(clip[2]);
    let miny = (a.1.min(b.1).min(c.1).floor() as i32).max(clip[1]);
    let maxy = (a.1.max(b.1).max(c.1).ceil() as i32).min(clip[3]);
    if minx >= maxx || miny >= maxy {
        return;
    }

    // Edge functions: e(p) = A*x + B*y + C, positive inside.
    let edge = |p0: (f32, f32), p1: (f32, f32)| {
        let ea = p0.1 - p1.1;
        let eb = p1.0 - p0.0;
        let ec = p0.0 * p1.1 - p0.1 * p1.0;
        (ea, eb, ec)
    };
    let e0 = edge(b, c); // weight of a
    let e1 = edge(c, a); // weight of b
    let e2 = edge(a, b); // weight of c

    let ca = rgba(va.color);
    let cb = rgba(vb.color);
    let cc = rgba(vc.color);
    let flat_color = va.color == vb.color && va.color == vc.color;
    let flat_uv = va.uv == vb.uv && va.uv == vc.uv;
    let inv = 1.0 / area;

    // Constant source colour for solid fills (the common case).
    let solid = if flat_uv {
        let t = tex.sample(va.uv.x, va.uv.y);
        if flat_color {
            Some(mul(t, ca))
        } else {
            None
        }
    } else {
        None
    };
    let flat_tex = if flat_uv {
        Some(tex.sample(va.uv.x, va.uv.y))
    } else {
        None
    };

    for y in miny..maxy {
        let py = y as f32 + 0.5;
        let px0 = minx as f32 + 0.5;
        let mut w0 = e0.0 * px0 + e0.1 * py + e0.2;
        let mut w1 = e1.0 * px0 + e1.1 * py + e1.2;
        let mut w2 = e2.0 * px0 + e2.1 * py + e2.2;
        let row = y as usize * w;
        for x in minx..maxx {
            if w0 >= 0.0 && w1 >= 0.0 && w2 >= 0.0 {
                let src = if let Some(s) = solid {
                    s
                } else {
                    let l0 = w0 * inv;
                    let l1 = w1 * inv;
                    let l2 = w2 * inv;
                    let col = if flat_color {
                        ca
                    } else {
                        [
                            ca[0] * l0 + cb[0] * l1 + cc[0] * l2,
                            ca[1] * l0 + cb[1] * l1 + cc[1] * l2,
                            ca[2] * l0 + cb[2] * l1 + cc[2] * l2,
                            ca[3] * l0 + cb[3] * l1 + cc[3] * l2,
                        ]
                    };
                    let t = match flat_tex {
                        Some(t) => t,
                        None => tex.sample(
                            va.uv.x * l0 + vb.uv.x * l1 + vc.uv.x * l2,
                            va.uv.y * l0 + vb.uv.y * l1 + vc.uv.y * l2,
                        ),
                    };
                    mul(t, col)
                };
                if src[3] > 0.0 {
                    let i = (row + x as usize) * 4;
                    let k = 1.0 - src[3] / 255.0;
                    let d = &mut buf[i..i + 4];
                    d[0] = (src[0] + d[0] as f32 * k + 0.5).min(255.0) as u8;
                    d[1] = (src[1] + d[1] as f32 * k + 0.5).min(255.0) as u8;
                    d[2] = (src[2] + d[2] as f32 * k + 0.5).min(255.0) as u8;
                    d[3] = (src[3] + d[3] as f32 * k + 0.5).min(255.0) as u8;
                }
            }
            w0 += e0.0;
            w1 += e1.0;
            w2 += e2.0;
        }
    }
}

#[inline]
fn mul(t: [f32; 4], c: [f32; 4]) -> [f32; 4] {
    [
        t[0] * c[0] / 255.0,
        t[1] * c[1] / 255.0,
        t[2] * c[2] / 255.0,
        t[3] * c[3] / 255.0,
    ]
}

/// Encode a premultiplied RGBA buffer as PNG (un-premultiplying), for tests
/// and screenshots.
#[allow(dead_code)]
pub fn write_png(path: &std::path::Path, w: usize, h: usize, px: &[u8]) -> std::io::Result<()> {
    let mut straight = px.to_vec();
    for p in straight.chunks_exact_mut(4) {
        let a = p[3] as u32;
        if a > 0 && a < 255 {
            for c in &mut p[..3] {
                *c = ((*c as u32 * 255 + a / 2) / a).min(255) as u8;
            }
        }
    }
    let f = std::fs::File::create(path)?;
    let mut enc = png::Encoder::new(std::io::BufWriter::new(f), w as u32, h as u32);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut wr = enc.write_header().map_err(std::io::Error::other)?;
    wr.write_image_data(&straight)
        .map_err(std::io::Error::other)
}

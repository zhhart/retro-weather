//! Interactive map: OpenStreetMap base tiles, open government radar overlays
//! and weather markers for home, favourites and the current location.
//!
//! Radar sources (all open data):
//! * NOAA NEXRAD composite (US), via the Iowa Environmental Mesonet tile cache
//! * Environment and Climate Change Canada GeoMet (Canada)
//! * Deutscher Wetterdienst (Germany)

use crate::draw::{self, text, Btn};
use crate::theme::{hex, rgba, Style, Theme};
use eframe::egui::{
    self, Align2, Color32, ColorImage, Id, Pos2, Rect, Sense, Stroke, TextureHandle,
    TextureOptions, Ui, Vec2,
};
use std::collections::{HashMap, HashSet};
use std::f64::consts::PI;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant, SystemTime};
use weather::api::{Brief, Client, Source};
use weather::config::Favorite;
use weather::eonet::Event;
use weather::location::Location;
use weather::units::Units;

const TILE: f32 = 256.0;
/// Texture memory kept for the base map and the radar; the least recently
/// used tiles beyond it are evicted. Radar frames for the time-lapse are only
/// held while it is in use, and `loop_zoom` keeps them within their budget.
const BASE_BYTES: usize = 16 << 20;
const RADAR_BYTES: usize = 32 << 20;
const LOOP_BYTES: usize = 128 << 20;
const MAX_ZOOM: f32 = 13.0;
const MIN_ZOOM: f32 = 2.0;
const RADAR_MAX_Z: u8 = 9;
/// Download threads for the base map. OpenStreetMap's tile policy
/// allows at most two.
const BASE_WORKERS: usize = 2;
/// Download threads for each radar service.
const RADAR_WORKERS: usize = 4;
/// Wait before a radar tile that failed is requested again.
const RADAR_RETRY: Duration = Duration::from_secs(20);
const BASE_CACHE_DAYS: u64 = 7;

/// Radar time-lapse: two hours in steps of ten minutes, then the live picture.
/// All three services keep at least three hours.
const FRAME_STEP: u32 = 10;
const PAST_FRAMES: usize = 12;
const FRAMES: usize = PAST_FRAMES + 1;
/// Age in minutes at which every service has published a picture.
const PUBLISH_DELAY: u32 = 12;
const FRAME_TIME: Duration = Duration::from_millis(350);
/// Pause on the newest picture before the loop starts over.
const LAST_FRAME_TIME: Duration = Duration::from_millis(1400);
/// Wait this long for a slow picture before skipping it.
const FRAME_PATIENCE: Duration = Duration::from_secs(3);
/// Frames stay in memory this long after the time-lapse was last used.
const LOOP_KEEP: Duration = Duration::from_secs(60);

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Layer {
    Base,
    Nexrad,
    Eccc,
    Dwd,
}

impl Layer {
    const RADAR: [Layer; 3] = [Layer::Nexrad, Layer::Eccc, Layer::Dwd];

    /// Coverage as (west, south, east, north) in degrees.
    fn coverage(self) -> (f64, f64, f64, f64) {
        match self {
            Layer::Base => (-180.0, -85.0, 180.0, 85.0),
            Layer::Nexrad => (-127.0, 22.0, -65.0, 51.0),
            Layer::Eccc => (-142.0, 41.0, -52.0, 72.0),
            Layer::Dwd => (2.0, 46.5, 16.5, 55.5),
        }
    }

    /// Download queue: a slow service must not hold up the others.
    fn queue(self) -> usize {
        self as usize
    }

    /// The radar services draw each picture on request, which takes about as
    /// long whatever its size, so radar is fetched as fewer, larger tiles: one
    /// zoom level up at twice the resolution.
    fn tile_px(self) -> usize {
        match self {
            Layer::Base => 256,
            _ => 512,
        }
    }

    /// Tile level to fetch for a map zoom level.
    fn tile_z(self, z: u8) -> u8 {
        match self {
            Layer::Base => z,
            _ => z.min(RADAR_MAX_Z).saturating_sub(1),
        }
    }

    fn tile_bytes(self) -> usize {
        self.tile_px() * self.tile_px() * 4
    }
}

/// Which picture of a layer a tile belongs to.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum When {
    /// The base map, which has no time.
    Base,
    /// Newest radar, fetched in this 5-minute slot.
    Live(u32),
    /// Radar at a past time, in minutes since 1970 (UTC).
    At(u32),
}

/// Times of the past radar frames, oldest first.
fn timeline(now_min: u32) -> [u32; PAST_FRAMES] {
    let last = now_min.saturating_sub(PUBLISH_DELAY) / FRAME_STEP * FRAME_STEP;
    std::array::from_fn(|i| last - (PAST_FRAMES - 1 - i) as u32 * FRAME_STEP)
}

/// (year, month, day, hour, minute) of a time in minutes since 1970.
fn civil(min: i64) -> (i64, i64, i64, i64, i64) {
    let (y, m, d) = weather::util::civil_from_days(min.div_euclid(1440));
    let t = min.rem_euclid(1440);
    (y, m, d, t / 60, t % 60)
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
struct Key {
    layer: Layer,
    z: u8,
    x: u32,
    y: u32,
    when: When,
}

// --------------------------------------------------------------- geometry

/// Length of the full map width in metres along this latitude.
fn world_metres(lat: f64) -> f32 {
    (40_075_016.7 * lat.to_radians().cos().max(0.01)) as f32
}

/// Longitude/latitude -> Web Mercator world coordinates in 0..1.
pub fn to_world(lat: f64, lon: f64) -> Vec2 {
    let lat = lat.clamp(-85.0511, 85.0511).to_radians();
    let x = (lon + 180.0) / 360.0;
    let y = (1.0 - (lat.tan() + 1.0 / lat.cos()).ln() / PI) / 2.0;
    Vec2::new(x as f32, y as f32)
}

fn tile_lonlat(z: u8, x: u32, y: u32) -> (f64, f64) {
    let n = (1u32 << z) as f64;
    let lon = x as f64 / n * 360.0 - 180.0;
    let lat = (PI * (1.0 - 2.0 * y as f64 / n)).sinh().atan().to_degrees();
    (lon, lat)
}

/// Tile bounds in EPSG:3857 metres: (minx, miny, maxx, maxy).
fn tile_bbox_m(z: u8, x: u32, y: u32) -> (f64, f64, f64, f64) {
    let r = 6378137.0 * PI;
    let size = 2.0 * r / (1u32 << z) as f64;
    let minx = -r + x as f64 * size;
    let maxy = r - y as f64 * size;
    (minx, maxy - size, minx + size, maxy)
}

fn intersects(layer: Layer, z: u8, x: u32, y: u32) -> bool {
    let (w, s, e, n) = layer.coverage();
    let (lon0, lat0) = tile_lonlat(z, x, y);
    let (lon1, lat1) = tile_lonlat(z, x + 1, y + 1);
    lon1 >= w && lon0 <= e && lat0 >= s && lat1 <= n
}

fn url(k: Key) -> String {
    let past = matches!(k.when, When::At(_));
    // (server, layer, minutes between pictures)
    let (base, layer, step) = match k.layer {
        Layer::Base => {
            return format!("https://tile.openstreetmap.org/{}/{}/{}.png", k.z, k.x, k.y);
        }
        Layer::Nexrad if past => (
            "https://mesonet.agron.iastate.edu/cgi-bin/wms/nexrad/n0q-t.cgi",
            "nexrad-n0q-wmst",
            5,
        ),
        Layer::Nexrad => (
            "https://mesonet.agron.iastate.edu/cgi-bin/wms/nexrad/n0q.cgi",
            "nexrad-n0q-900913",
            5,
        ),
        // Only answers for exact times.
        Layer::Eccc => ("https://geo.weather.gc.ca/geomet", "RADAR_1KM_RRAI", 6),
        Layer::Dwd => (
            "https://maps.dwd.de/geoserver/dwd/wms",
            "dwd:Niederschlagsradar",
            5,
        ),
    };
    let time = match k.when {
        When::At(t) => {
            let (y, m, d, h, mi) = civil((t / step * step) as i64);
            format!("&TIME={y:04}-{m:02}-{d:02}T{h:02}:{mi:02}:00Z")
        }
        _ => String::new(),
    };
    let (a, b, c, d) = tile_bbox_m(k.z, k.x, k.y);
    let px = k.layer.tile_px();
    format!(
        "{base}?SERVICE=WMS&VERSION=1.3.0&REQUEST=GetMap&LAYERS={layer}&STYLES=&CRS=EPSG:3857\
         &BBOX={a:.1},{b:.1},{c:.1},{d:.1}&WIDTH={px}&HEIGHT={px}&FORMAT=image/png&TRANSPARENT=TRUE{time}"
    )
}

// ------------------------------------------------------------ tile loading

/// Tint that draws the radar at `opacity` percent. Textures are
/// premultiplied, so every channel is scaled by the same factor; a tint with
/// gamma-encoded colour but linear alpha (`Color32::from_white_alpha`) adds
/// more colour than it removes background and washes the radar out to white.
fn radar_tint(opacity: u32) -> Color32 {
    let a = (opacity.clamp(10, 100) as f32 * 2.55).round() as u8;
    Color32::from_rgba_premultiplied(a, a, a, a)
}

/// Decode a PNG to RGBA. Returns None for images that are fully transparent
/// (common for radar tiles with no precipitation), so no texture is kept.
fn decode_png(bytes: &[u8], layer: Layer) -> Result<Option<ColorImage>, String> {
    let mut dec = png::Decoder::new(std::io::Cursor::new(bytes));
    dec.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = dec.read_info().map_err(|e| e.to_string())?;
    let mut buf = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).map_err(|e| e.to_string())?;
    let (w, h) = (info.width as usize, info.height as usize);
    let px = &buf[..info.buffer_size()];
    let mut rgba: Vec<u8> = match info.color_type {
        png::ColorType::Rgba => px.to_vec(),
        png::ColorType::Rgb => px
            .chunks_exact(3)
            .flat_map(|c| [c[0], c[1], c[2], 255])
            .collect(),
        png::ColorType::GrayscaleAlpha => px
            .chunks_exact(2)
            .flat_map(|c| [c[0], c[0], c[0], c[1]])
            .collect(),
        png::ColorType::Grayscale => px.iter().flat_map(|g| [*g, *g, *g, 255]).collect(),
        png::ColorType::Indexed => return Err("unexpanded palette".into()),
    };
    if rgba.len() != w * h * 4 {
        return Err("unexpected image size".into());
    }
    if layer == Layer::Dwd {
        // DWD tiles draw a magenta coverage outline and a grey fill outside
        // coverage; precipitation is always a saturated colour, so drop the rest.
        for p in rgba.chunks_exact_mut(4) {
            let (r, g, b) = (p[0] as i32, p[1] as i32, p[2] as i32);
            let grey = (r - g).abs() < 16 && (g - b).abs() < 16;
            let magenta = r > 170 && b > 170 && g < 110;
            if grey || magenta {
                p[3] = 0;
            }
        }
    }
    if rgba.chunks_exact(4).all(|p| p[3] == 0) {
        return Ok(None);
    }
    Ok(Some(ColorImage::from_rgba_unmultiplied([w, h], &rgba)))
}

fn disk_path(k: Key) -> Option<std::path::PathBuf> {
    (k.layer == Layer::Base).then_some(())?;
    weather::config::cache_dir().map(|d| {
        d.join("tiles")
            .join("osm")
            .join(k.z.to_string())
            .join(k.x.to_string())
            .join(format!("{}.png", k.y))
    })
}

fn load_tile(client: &Client, k: Key) -> Result<Option<ColorImage>, String> {
    let path = disk_path(k);
    if let Some(p) = &path {
        let fresh = std::fs::metadata(p)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| SystemTime::now().duration_since(t).ok())
            .map(|age| age < Duration::from_secs(BASE_CACHE_DAYS * 86400))
            .unwrap_or(false);
        if fresh {
            if let Ok(bytes) = std::fs::read(p) {
                if let Ok(img) = decode_png(&bytes, k.layer) {
                    return Ok(img);
                }
            }
        }
    }
    // Seconds allowed for each attempt. The US radar normally answers within a
    // second or two but now and then stalls while connecting, so the first
    // attempt is short; the other two draw each picture on request.
    let (first, retry) = match k.layer {
        Layer::Base => (20, None),
        Layer::Nexrad => (10, Some(20)),
        Layer::Eccc | Layer::Dwd => (45, Some(45)),
    };
    let get = |secs| client.get_bytes(&url(k), 2 << 20, Duration::from_secs(secs));
    let bytes = match (get(first), retry) {
        // A dropped connection leaves a hole in the picture; try once more.
        (Err(e), Some(secs)) if !e.starts_with("HTTP ") => get(secs)?,
        (r, _) => r?,
    };
    let img = decode_png(&bytes, k.layer)?;
    if let Some(p) = &path {
        if let Some(dir) = p.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(p, &bytes);
    }
    Ok(img)
}

/// Shared work queue: newest requests first, so the visible area loads first.
#[derive(Default)]
struct Queue {
    wanted: Mutex<Vec<Key>>,
    signal: Condvar,
}

struct Loaded {
    key: Key,
    image: Result<Option<ColorImage>, String>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Blank {
    /// Downloaded, but there is nothing on it.
    Clear,
    Failed,
}

struct Tiles {
    textures: HashMap<Key, (TextureHandle, u64)>,
    /// Tiles without a picture, with when we learned it.
    empty: HashMap<Key, (Instant, Blank)>,
    inflight: HashSet<Key>,
    /// One per layer.
    queues: [Arc<Queue>; 4],
    tx: Sender<Loaded>,
    rx: Receiver<Loaded>,
    started: [bool; 4],
    frame: u64,
}

impl Tiles {
    fn new() -> Self {
        let (tx, rx) = channel();
        Tiles {
            textures: HashMap::new(),
            empty: HashMap::new(),
            inflight: HashSet::new(),
            queues: Default::default(),
            tx,
            rx,
            started: [false; 4],
            frame: 0,
        }
    }

    /// Start the download threads of a queue the first time it has work.
    fn start(&mut self, qi: usize, client: &Client, ctx: &egui::Context) {
        if std::mem::replace(&mut self.started[qi], true) {
            return;
        }
        {
            let q = &self.queues[qi];
            let workers = if qi == Layer::Base.queue() {
                BASE_WORKERS
            } else {
                RADAR_WORKERS
            };
            for _ in 0..workers {
                let (q, tx, client, ctx) =
                    (q.clone(), self.tx.clone(), client.clone(), ctx.clone());
                std::thread::Builder::new()
                    .name("map-tiles".into())
                    .stack_size(256 * 1024)
                    .spawn(move || loop {
                        let key = {
                            let mut w = q.wanted.lock().unwrap_or_else(|e| e.into_inner());
                            while w.is_empty() {
                                w = q.signal.wait(w).unwrap_or_else(|e| e.into_inner());
                            }
                            w.pop()
                        };
                        let Some(key) = key else { continue };
                        let image = load_tile(&client, key);
                        if tx.send(Loaded { key, image }).is_err() {
                            return;
                        }
                        ctx.request_repaint();
                    })
                    .ok();
            }
        }
    }

    /// Upload finished downloads as textures.
    fn receive(&mut self, ctx: &egui::Context) {
        while let Ok(l) = self.rx.try_recv() {
            self.inflight.remove(&l.key);
            if std::env::var_os("WEATHER_DEBUG").is_some() {
                eprintln!(
                    "[map] {:?} z{} {}/{} -> {:?}",
                    l.key.layer,
                    l.key.z,
                    l.key.x,
                    l.key.y,
                    l.image.as_ref().map(|o| o.is_some())
                );
            }
            match l.image {
                Ok(Some(img)) => {
                    let name =
                        format!("tile-{:?}-{}-{}-{}", l.key.layer, l.key.z, l.key.x, l.key.y);
                    let tex = ctx.load_texture(name, img, TextureOptions::LINEAR);
                    self.textures.insert(l.key, (tex, self.frame));
                }
                Ok(None) => {
                    self.empty.insert(l.key, (Instant::now(), Blank::Clear));
                }
                Err(_) => {
                    self.empty.insert(l.key, (Instant::now(), Blank::Failed));
                }
            }
        }
    }

    fn get(&mut self, k: Key) -> Option<egui::TextureId> {
        let frame = self.frame;
        self.textures.get_mut(&k).map(|(t, used)| {
            *used = frame;
            t.id()
        })
    }

    fn is_empty(&self, k: &Key) -> bool {
        // Failed radar is retried soon, other blanks after ten minutes.
        self.empty.get(k).is_some_and(|(t, why)| {
            let wait = match (why, k.layer) {
                (Blank::Failed, l) if l != Layer::Base => RADAR_RETRY,
                _ => Duration::from_secs(600),
            };
            t.elapsed() < wait
        })
    }

    /// The download finished, with or without a picture.
    fn settled(&self, k: &Key) -> bool {
        self.textures.contains_key(k) || self.empty.contains_key(k)
    }

    fn failed(&self, k: &Key) -> bool {
        matches!(self.empty.get(k), Some((_, Blank::Failed)))
    }

    /// Keep these tiles from being evicted as unused.
    fn touch(&mut self, keys: impl Iterator<Item = Key>) {
        for k in keys {
            self.get(k);
        }
    }

    /// Replace the work queue with the tiles needed now (most important last).
    /// Keys still waiting in the old queue are forgotten; keys a worker has
    /// already taken stay in flight until their result arrives.
    fn request(&mut self, wanted: Vec<Key>, client: &Client, ctx: &egui::Context) {
        for (qi, queue) in self.queues.clone().iter().enumerate() {
            let mut q = queue.wanted.lock().unwrap_or_else(|e| e.into_inner());
            for k in q.drain(..) {
                self.inflight.remove(&k);
            }
            for &k in wanted.iter().filter(|k| k.layer.queue() == qi) {
                if !self.textures.contains_key(&k)
                    && !self.inflight.contains(&k)
                    && !self.is_empty(&k)
                {
                    self.inflight.insert(k);
                    q.push(k);
                }
            }
            let work = !q.is_empty();
            drop(q);
            if work {
                self.start(qi, client, ctx);
                queue.signal.notify_all();
            }
        }
    }

    /// Drop radar pictures that are no longer needed, then the least recently
    /// used tiles beyond the memory limits.
    fn evict(&mut self, keep: impl Fn(When) -> bool, radar_bytes: usize) {
        self.textures
            .retain(|k, _| k.when == When::Base || keep(k.when));
        self.empty.retain(|k, (t, _)| match k.when {
            When::Base => t.elapsed() < Duration::from_secs(600),
            w => keep(w),
        });
        for (radar, cap) in [(false, BASE_BYTES), (true, radar_bytes)] {
            let mut keys: Vec<(u64, Key)> = self
                .textures
                .iter()
                .filter(|(k, _)| (k.layer != Layer::Base) == radar)
                .map(|(k, (_, f))| (*f, *k))
                .collect();
            let mut total: usize = keys.iter().map(|(_, k)| k.layer.tile_bytes()).sum();
            if total > cap {
                keys.sort_by_key(|(f, _)| *f);
                for (_, k) in &keys {
                    if total <= cap {
                        break;
                    }
                    self.textures.remove(k);
                    total -= k.layer.tile_bytes();
                }
            }
        }
    }
}

// -------------------------------------------------------------- time-lapse

/// State of the radar time-lapse.
struct Playback {
    playing: bool,
    /// Selected frame time (minutes since 1970); None is the live picture.
    pos: Option<u32>,
    /// Where the user left the slider, so that it is not moved under them.
    slider: f32,
    /// When the next frame is due.
    due: Instant,
    used: Option<Instant>,
    /// Picture last drawn completely, held while the next one loads.
    shown: Option<When>,
    /// Frames downloaded for the current view.
    loaded: usize,
    /// The selected frame has not finished downloading.
    waiting: bool,
    /// Part of the selected frame could not be downloaded.
    gaps: bool,
}

/// What the playback controls display.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct RadarStatus {
    pub playing: bool,
    index: usize,
    /// Age in minutes of the selected past frame.
    age: Option<u32>,
    loaded: usize,
    waiting: bool,
    gaps: bool,
}

impl Playback {
    fn new() -> Self {
        Playback {
            playing: false,
            pos: None,
            slider: 1.0,
            due: Instant::now(),
            used: None,
            shown: None,
            loaded: 0,
            waiting: false,
            gaps: false,
        }
    }

    /// A past frame is selected or the loop is running.
    fn active(&self) -> bool {
        self.playing || self.pos.is_some()
    }

    fn keep_frames(&self) -> bool {
        self.active() || self.used.is_some_and(|t| t.elapsed() < LOOP_KEEP)
    }

    /// Index of the selected frame; the live picture is the last one.
    fn index(&self, times: &[u32; PAST_FRAMES]) -> usize {
        match self.pos {
            None => PAST_FRAMES,
            Some(t) => times.iter().rposition(|x| *x <= t).unwrap_or(0),
        }
    }

    fn select(&mut self, i: usize, times: &[u32; PAST_FRAMES]) {
        self.pos = times.get(i).copied();
        self.used = Some(Instant::now());
    }

    /// Move to the next frame if it is time. A frame that is still loading is
    /// waited for, and skipped when it takes too long.
    fn advance(&mut self, now: Instant, times: &[u32; PAST_FRAMES], ready: impl Fn(usize) -> bool) {
        if !self.playing || now < self.due {
            return;
        }
        let cur = self.index(times);
        let next = (cur + 1) % FRAMES;
        let pick = if ready(next) {
            Some(next)
        } else if now - self.due > FRAME_PATIENCE {
            (2..FRAMES).map(|k| (cur + k) % FRAMES).find(|i| ready(*i))
        } else {
            None
        };
        if let Some(i) = pick {
            self.select(i, times);
            self.due = now
                + if i == PAST_FRAMES {
                    LAST_FRAME_TIME
                } else {
                    FRAME_TIME
                };
        }
    }
}

/// Most memory a full set of frames of these tiles can take.
fn loop_bytes(tiles: &[Key]) -> usize {
    FRAMES * tiles.iter().map(|k| k.layer.tile_bytes()).sum::<usize>()
}

fn now_min() -> u32 {
    (weather::util::now_unix() / 60.0) as u32
}

// ----------------------------------------------------------------- markers

#[derive(Clone, Copy, PartialEq)]
pub enum MarkerKind {
    Current,
    Home,
    Favorite,
    /// Where the computer is ("My location").
    Here,
}

pub struct Marker {
    pub place: Favorite,
    pub kind: MarkerKind,
}

impl Marker {
    /// Stands for the computer's own position.
    fn is_here(&self, here: (f64, f64, f64)) -> bool {
        matches!(self.kind, MarkerKind::Here | MarkerKind::Current)
            && (self.place.lat - here.0).abs() < 0.0051
            && (self.place.lon - here.1).abs() < 0.0051
    }
}

pub enum Action {
    Go(Favorite),
    /// Open the Natural Events tab with this event selected.
    EventDetails(String),
    /// "My location" was pressed.
    Locate,
}

/// Persisted layer options.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Layers {
    pub events: bool,
    /// Radar opacity in percent (10..=100).
    pub radar_opacity: u32,
}

/// Map commands from native toolbar controls.
#[allow(dead_code)]
#[derive(Clone, Copy, Debug)]
pub enum MapCmd {
    Zoom(f32),
    FitPlaces,
    FitEvents,
}

pub struct MapState {
    /// Leave out the painted zoom / layer controls (native front ends show
    /// their own).
    pub native_controls: bool,
    cmds: Vec<MapCmd>,
    center: Vec2,
    zoom: f32,
    fitted: bool,
    /// The computer's position (latitude, longitude, accuracy in metres).
    pub here: Option<(f64, f64, f64)>,
    /// Points to frame on the next draw (set by `focus`).
    focus_pts: Option<Vec<Vec2>>,
    pub selected_event: Option<String>,
    pub radar: bool,
    /// Where marker conditions for US places come from.
    pub source: Source,
    /// 12-hour clock for radar times.
    pub clock12: bool,
    play: Playback,
    tiles: Tiles,
    /// Weather at the markers, in degrees Celsius.
    briefs: Vec<Option<Brief>>,
    brief_key: String,
    brief_at: Option<Instant>,
    brief_rx: Option<Receiver<(String, Vec<Option<Brief>>)>>,
}

impl MapState {
    pub fn new() -> Self {
        MapState {
            native_controls: false,
            cmds: Vec::new(),
            center: Vec2::new(0.5, 0.4),
            zoom: 3.0,
            fitted: false,
            here: None,
            focus_pts: None,
            selected_event: None,
            radar: true,
            source: Source::default(),
            clock12: true,
            play: Playback::new(),
            tiles: Tiles::new(),
            briefs: Vec::new(),
            brief_key: String::new(),
            brief_at: None,
            brief_rx: None,
        }
    }

    /// Free all map textures (called when the map is not visible for a while).
    /// Returns true if anything was freed.
    pub fn release(&mut self) -> bool {
        let had = !self.tiles.textures.is_empty();
        self.tiles.textures = HashMap::new();
        self.tiles.empty = HashMap::new();
        self.play = Playback::new();
        had
    }

    /// Start or pause the radar time-lapse.
    pub fn toggle_play(&mut self) {
        self.play.playing = !self.play.playing;
        self.play.used = Some(Instant::now());
        self.play.due = Instant::now();
    }

    /// Select a radar frame by slider position (0 oldest, 1 live).
    pub fn scrub(&mut self, v: f32) {
        self.play.playing = false;
        self.play.slider = v.clamp(0.0, 1.0);
        let i = (self.play.slider * PAST_FRAMES as f32).round() as usize;
        self.play.select(i, &timeline(now_min()));
    }

    /// Slider position of the selected frame.
    pub fn scrub_value(&self) -> f32 {
        let i = self.play.index(&timeline(now_min()));
        if (self.play.slider * PAST_FRAMES as f32).round() as usize == i {
            self.play.slider
        } else {
            i as f32 / PAST_FRAMES as f32
        }
    }

    /// Changes whenever the playback controls need redrawing.
    pub fn radar_status(&self) -> RadarStatus {
        RadarStatus {
            playing: self.play.playing,
            index: self.play.index(&timeline(now_min())),
            age: self.play.pos.map(|t| now_min().saturating_sub(t)),
            loaded: self.play.loaded,
            waiting: self.play.waiting,
            gaps: self.play.gaps,
        }
    }

    /// Time of the selected radar picture, on this computer's clock.
    pub fn radar_label(&self) -> String {
        let p = &self.play;
        let when = match p.pos {
            None => "Latest".to_string(),
            Some(t) => {
                let local = t as i64 + crate::app_core::local_offset_secs() / 60;
                let (y, m, d, h, mi) = civil(local);
                let iso = format!("{y:04}-{m:02}-{d:02}T{h:02}:{mi:02}");
                weather::util::fmt_time(&iso, self.clock12)
                    .trim()
                    .to_string()
            }
        };
        if p.playing && p.loaded < FRAMES {
            format!("{when}, loading {}/{FRAMES}", p.loaded)
        } else if p.waiting {
            format!("{when}, loading")
        } else if p.gaps {
            format!("{when}, incomplete")
        } else if let Some(t) = p.pos {
            format!("{when}, {} min ago", now_min().saturating_sub(t))
        } else {
            when
        }
    }

    fn world_px(&self) -> f32 {
        TILE * 2f32.powf(self.zoom)
    }

    fn to_screen(&self, rect: Rect, w: Vec2) -> Pos2 {
        rect.center() + (w - self.center) * self.world_px()
    }

    /// Queue a command for the next draw.
    #[allow(dead_code)]
    pub fn command(&mut self, c: MapCmd) {
        self.cmds.push(c);
    }

    /// Frame these (lat, lon) points on the next draw.
    pub fn focus(&mut self, pts: &[(f64, f64)]) {
        if !pts.is_empty() {
            self.focus_pts = Some(pts.iter().map(|(a, b)| to_world(*a, *b)).collect());
            self.fitted = true;
        }
    }

    /// Centre on a position, close enough to recognise the area.
    pub fn go_to(&mut self, lat: f64, lon: f64, accuracy_m: f64) {
        self.center = to_world(lat, lon);
        // A rough estimate gets a wider view.
        self.zoom = if accuracy_m > 5_000.0 {
            7.5
        } else {
            self.zoom.max(9.0)
        };
        self.focus_pts = None;
        self.fitted = true;
    }

    /// The blue "you are here" dot with its accuracy circle.
    fn draw_here(&self, p: &egui::Painter, rect: Rect) {
        let Some((lat, lon, accuracy)) = self.here else {
            return;
        };
        let at = self.to_screen(rect, to_world(lat, lon));
        let blue = hex(0x1A73E8);
        let r = accuracy as f32 / world_metres(lat) * self.world_px();
        if r > 9.0 && at.distance(rect.center()) - r < rect.size().length() {
            p.circle_filled(at, r, rgba(0x1A73E8, 34));
            p.circle_stroke(at, r, Stroke::new(1.0_f32, rgba(0x1A73E8, 120)));
        }
        p.circle_filled(at + Vec2::new(0.0, 1.0), 9.0, rgba(0x000000, 50));
        p.circle_filled(at, 8.0, Color32::WHITE);
        p.circle_filled(at, 5.5, blue);
    }

    fn fit(&mut self, rect: Rect, markers: &[Marker]) {
        let pts: Vec<Vec2> = markers
            .iter()
            .map(|m| to_world(m.place.lat, m.place.lon))
            .collect();
        self.fit_world(rect, &pts);
    }

    fn fit_world(&mut self, rect: Rect, pts: &[Vec2]) {
        if pts.is_empty() {
            return;
        }
        let (mut lo, mut hi) = (pts[0], pts[0]);
        for p in pts {
            lo = lo.min(*p);
            hi = hi.max(*p);
        }
        self.center = (lo + hi) / 2.0;
        let span = (hi - lo).max(Vec2::splat(1e-6));
        if span.x < 1e-4 && span.y < 1e-4 {
            self.zoom = 7.0;
            return;
        }
        let z = ((rect.width() * 0.7) / (span.x * TILE))
            .min((rect.height() * 0.6) / (span.y * TILE))
            .log2();
        self.zoom = if pts.len() == 1 {
            7.0
        } else {
            z.clamp(MIN_ZOOM, 9.0)
        };
    }

    fn update_briefs(&mut self, client: &Client, markers: &[Marker], ctx: &egui::Context) {
        if let Some(rx) = &self.brief_rx {
            if let Ok((key, b)) = rx.try_recv() {
                if key == self.brief_key {
                    self.briefs = b;
                }
                self.brief_rx = None;
            }
        }
        let key = markers
            .iter()
            .map(|m| format!("{:.3},{:.3};", m.place.lat, m.place.lon))
            .collect::<String>()
            + self.source.key();
        let stale = self
            .brief_at
            .map(|t| t.elapsed() > Duration::from_secs(15 * 60))
            .unwrap_or(true);
        if (key != self.brief_key || stale) && self.brief_rx.is_none() {
            if key != self.brief_key {
                self.briefs = vec![None; markers.len()];
            }
            self.brief_key = key.clone();
            self.brief_at = Some(Instant::now());
            let places: Vec<Location> = markers
                .iter()
                .map(|m| crate::app_core::fav_to_loc(&m.place))
                .collect();
            let source = self.source;
            let (tx, rx) = channel();
            let (client, ctx) = (client.clone(), ctx.clone());
            std::thread::spawn(move || {
                let b = weather::nws::briefs(source, &client, &places, Units::METRIC);
                let _ = tx.send((key, b));
                ctx.request_repaint();
            });
            self.brief_rx = Some(rx);
        }
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        th: &Theme,
        client: &Client,
        markers: &[Marker],
        events: &[&Event],
        layers: &mut Layers,
        units: Units,
    ) -> Option<Action> {
        let ctx = ui.ctx().clone();
        self.tiles.frame += 1;
        self.tiles.receive(&ctx);
        self.update_briefs(client, markers, &ctx);
        if !self.fitted {
            self.fit(rect, markers);
            self.fitted = true;
        }
        if let Some(pts) = self.focus_pts.take() {
            self.fit_world(rect, &pts);
            self.zoom = self.zoom.min(8.0);
        }
        for c in std::mem::take(&mut self.cmds) {
            match c {
                MapCmd::Zoom(dz) => self.zoom_at(rect, None, dz),
                MapCmd::FitPlaces => self.fit(rect, markers),
                MapCmd::FitEvents => {
                    let pts: Vec<Vec2> = events
                        .iter()
                        .filter_map(|e| e.latest())
                        .map(|f| to_world(f.lat, f.lon))
                        .collect();
                    layers.events = true;
                    self.fit_world(rect, &pts);
                }
            }
        }

        // ---- interaction
        let resp = ui.interact(rect, Id::new("map-area"), Sense::click_and_drag());
        if resp.dragged() {
            self.center -= resp.drag_delta() / self.world_px();
        }
        if resp.hovered() {
            let (scroll, pinch) = ui.input(|i| (i.smooth_scroll_delta.y, i.zoom_delta()));
            let dz = scroll / 240.0 + pinch.log2();
            if dz.abs() > 1e-4 {
                self.zoom_at(rect, resp.hover_pos(), dz);
            }
            ui.ctx().set_cursor_icon(if resp.dragged() {
                egui::CursorIcon::Grabbing
            } else {
                egui::CursorIcon::Grab
            });
        }
        if resp.double_clicked() {
            self.zoom_at(rect, resp.hover_pos(), 1.0);
        } else if resp.clicked() {
            self.selected_event = None;
        }
        self.center.y = self.center.y.clamp(0.0, 1.0);
        self.center.x = self.center.x.clamp(0.0, 1.0);

        let p = ui.painter_at(rect);
        p.rect_filled(rect, 0, hex(0xAAD3DF)); // ocean colour while tiles load

        // ---- base map
        let tint = match th.style {
            Style::Broadcast => Color32::from_rgb(150, 175, 255),
            _ => Color32::WHITE,
        };
        let z = self.zoom.round().clamp(0.0, MAX_ZOOM) as u8;
        let base: Vec<Key> = self
            .view(rect, Layer::Base, z)
            .into_iter()
            .map(|(x, y)| Key {
                layer: Layer::Base,
                z,
                x,
                y,
                when: When::Base,
            })
            .collect();
        self.draw_tiles(&p, rect, &base, tint);
        let loading_base = base.iter().any(|k| !self.tiles.settled(k));
        let mut wanted = base;

        // ---- radar
        let live = When::Live(now_min() / 5);
        let mut keep = vec![live];
        if self.radar {
            keep = self.show_radar(&p, rect, z, live, layers.radar_opacity, &mut wanted);
        } else if self.play.keep_frames() {
            self.play = Playback::new();
        }
        self.tiles.request(wanted, client, &ctx);
        if loading_base {
            let msg = "Loading map…";
            let r = Rect::from_center_size(
                rect.center_bottom() - Vec2::new(0.0, 84.0),
                Vec2::new(draw::text_width(&p, msg, 12.5, true) + 24.0, 26.0),
            );
            draw::card(&p, r, th, false);
            let tc = ink(th);
            text(
                &p,
                r.center(),
                Align2::CENTER_CENTER,
                msg,
                12.5,
                tc,
                true,
                th.shadow,
            );
        }
        let bytes = if self.play.keep_frames() {
            LOOP_BYTES + RADAR_BYTES
        } else {
            RADAR_BYTES
        };
        self.tiles.evict(|w| keep.contains(&w), bytes);

        // ---- natural-event tracks and outlines (under the markers)
        if layers.events {
            self.event_paths(&p, rect, events);
        }

        // ---- markers and controls live on an overlay layer above the map, so
        // their clicks are never taken by the map's drag handling.
        let mut action = None;
        let positions: Vec<Pos2> = markers
            .iter()
            .map(|m| {
                // The place is rounded; its marker belongs on the exact dot.
                let (lat, lon) = match self.here {
                    Some(h) if m.is_here(h) => (h.0, h.1),
                    _ => (m.place.lat, m.place.lon),
                };
                self.to_screen(rect, to_world(lat, lon))
            })
            .collect();
        self.draw_here(&p, rect);
        let briefs = std::mem::take(&mut self.briefs);
        egui::Area::new(Id::new("map-overlay"))
            .order(egui::Order::Middle)
            .fixed_pos(rect.min)
            .show(&ctx, |ui| {
                ui.set_clip_rect(rect);
                let op = ui.painter().with_clip_rect(rect);
                if layers.events {
                    if let Some(a) = self.event_markers(ui, &op, rect, th, events, units) {
                        action = Some(a);
                    }
                }
                // Draw the current location last so it sits on top.
                let mut order: Vec<usize> = (0..markers.len()).collect();
                order.sort_by_key(|i| markers[*i].kind == MarkerKind::Current);
                for i in order {
                    if !rect.expand(60.0).contains(positions[i]) {
                        continue;
                    }
                    if let Some(a) = marker(
                        ui,
                        &op,
                        positions[i],
                        &markers[i],
                        briefs.get(i).copied().flatten().map(|b| Brief {
                            temp: b.temp.map(|c| units.from_celsius(c)),
                            ..b
                        }),
                        th,
                        i,
                        self.here.is_some_and(|h| markers[i].is_here(h)),
                    ) {
                        action = Some(a);
                    }
                }
                if !self.native_controls {
                    if self.controls(ui, rect, th, markers, events, layers) {
                        action = Some(Action::Locate);
                    }
                    if self.radar {
                        self.playback_bar(ui, rect, th);
                    }
                }
            });
        self.briefs = briefs;
        let attribution = if layers.events {
            "© OpenStreetMap contributors · Radar: NOAA NWS (IEM), ECCC, DWD · Events: NASA EONET"
        } else {
            "© OpenStreetMap contributors · Radar: NOAA NWS (IEM), ECCC, DWD"
        };
        let tw = draw::text_width(&p, attribution, 10.5, false);
        let ar = Rect::from_min_size(
            rect.right_bottom() - Vec2::new(tw + 12.0, 18.0),
            Vec2::new(tw + 12.0, 18.0),
        );
        p.rect_filled(ar, 0, rgba(0xFFFFFF, 190));
        text(
            &p,
            ar.center(),
            Align2::CENTER_CENTER,
            attribution,
            10.5,
            hex(0x333333),
            false,
            None,
        );
        action
    }

    fn zoom_at(&mut self, rect: Rect, at: Option<Pos2>, dz: f32) {
        let at = at.unwrap_or(rect.center());
        let before = self.center + (at - rect.center()) / self.world_px();
        self.zoom = (self.zoom + dz).clamp(MIN_ZOOM, MAX_ZOOM);
        let after = self.center + (at - rect.center()) / self.world_px();
        self.center += before - after;
    }

    /// Tiles of a layer that are in view at tile level `z`.
    fn view(&self, rect: Rect, layer: Layer, z: u8) -> Vec<(u32, u32)> {
        let n = 1u32 << z;
        let tl = self.center - rect.size() / 2.0 / self.world_px();
        let br = self.center + rect.size() / 2.0 / self.world_px();
        if tl.x > 1.0 || tl.y > 1.0 {
            return Vec::new();
        }
        let x0 = (tl.x * n as f32).floor().max(0.0) as u32;
        let y0 = (tl.y * n as f32).floor().max(0.0) as u32;
        let x1 = ((br.x * n as f32).floor() as u32).min(n - 1);
        let y1 = ((br.y * n as f32).floor() as u32).min(n - 1);
        (y0..=y1)
            .flat_map(|y| (x0..=x1).map(move |x| (x, y)))
            .filter(|(x, y)| layer == Layer::Base || intersects(layer, z, *x, *y))
            .collect()
    }

    /// Radar tiles in view as keys without a time (`When::Base`).
    fn radar_view(&self, rect: Rect, z: u8) -> Vec<Key> {
        let mut out = Vec::new();
        for layer in Layer::RADAR {
            let z = layer.tile_z(z);
            out.extend(self.view(rect, layer, z).into_iter().map(|(x, y)| Key {
                layer,
                z,
                x,
                y,
                when: When::Base,
            }));
        }
        out
    }

    /// Draw the selected radar frame, queue what is missing, and run the
    /// time-lapse. Returns the frames to keep in memory.
    fn show_radar(
        &mut self,
        p: &egui::Painter,
        rect: Rect,
        z: u8,
        live: When,
        opacity: u32,
        wanted: &mut Vec<Key>,
    ) -> Vec<When> {
        let times = timeline(now_min());
        // A selected frame that has aged out gives way to the oldest one left.
        self.play.pos = self.play.pos.map(|t| t.max(times[0]));
        let looping = self.play.keep_frames();
        let mut z = z;
        let mut tiles = self.radar_view(rect, z);
        // On a large window, use coarser tiles so all frames fit in memory.
        while looping && z > 0 && loop_bytes(&tiles) > LOOP_BYTES {
            z -= 1;
            tiles = self.radar_view(rect, z);
        }
        let frame = |i: usize| times.get(i).map_or(live, |t| When::At(*t));
        let keys = |w: When| tiles.iter().map(move |k| Key { when: w, ..*k });

        let store = &self.tiles;
        let ready = |w: When| keys(w).all(|k| store.settled(&k));
        self.play
            .advance(Instant::now(), &times, |i| ready(frame(i)));
        let cur = self.play.index(&times);
        let target = frame(cur);
        let complete = ready(target);
        let draw = match self.play.shown {
            Some(s) if !complete && s != target && ready(s) => s,
            _ => target,
        };
        if complete {
            self.play.shown = Some(target);
        }
        self.play.waiting = !complete;
        self.play.gaps = keys(draw).any(|k| store.failed(&k));
        self.play.loaded = if self.play.active() {
            (0..FRAMES).filter(|i| ready(frame(*i))).count()
        } else {
            0
        };

        let shown: Vec<Key> = keys(draw).collect();
        self.draw_tiles(p, rect, &shown, radar_tint(opacity));

        // The queue takes the last entry first: the selected frame, then the
        // ones that follow it in the loop.
        if self.play.active() {
            for i in (1..FRAMES).rev().map(|k| (cur + k) % FRAMES) {
                wanted.extend(keys(frame(i)));
            }
        }
        wanted.extend(keys(target));

        let mut keep = vec![live, draw];
        if looping {
            keep.extend((0..PAST_FRAMES).map(frame));
            for i in 0..FRAMES {
                self.tiles.touch(keys(frame(i)));
            }
        }
        if self.play.playing {
            let wait = self.play.due.saturating_duration_since(Instant::now());
            // Overdue means a frame is loading; look again shortly.
            p.ctx()
                .request_repaint_after(if wait.is_zero() { FRAME_TIME } else { wait });
        } else if looping && !self.play.active() {
            p.ctx().request_repaint_after(LOOP_KEEP);
        }
        if self.play.gaps {
            // Come back to fetch the missing tiles again.
            p.ctx().request_repaint_after(RADAR_RETRY);
        }
        keep
    }

    /// Draw tiles; one that is still loading shows part of a coarser tile.
    fn draw_tiles(&mut self, p: &egui::Painter, rect: Rect, keys: &[Key], tint: Color32) {
        let uv_full = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
        for &key in keys {
            let Key { z, x, y, .. } = key;
            let n = (1u32 << z) as f32;
            let w = Vec2::new(x as f32 / n, y as f32 / n);
            let r = Rect::from_min_size(self.to_screen(rect, w), Vec2::splat(self.world_px() / n));
            if let Some(id) = self.tiles.get(key) {
                p.image(id, r, uv_full, tint);
                continue;
            }
            for up in 1..=z.min(4) {
                let (px, py) = (x >> up, y >> up);
                let parent = Key {
                    z: z - up,
                    x: px,
                    y: py,
                    ..key
                };
                if let Some(id) = self.tiles.get(parent) {
                    let f = 1.0 / (1u32 << up) as f32;
                    let (ox, oy) = ((x - (px << up)) as f32 * f, (y - (py << up)) as f32 * f);
                    let uv = Rect::from_min_size(Pos2::new(ox, oy), Vec2::splat(f));
                    p.image(id, r, uv, tint);
                    break;
                }
            }
        }
    }

    /// Painted time-lapse controls along the bottom of the map.
    fn playback_bar(&mut self, ui: &mut Ui, rect: Rect, th: &Theme) {
        let p = ui.painter().with_clip_rect(rect);
        let w = (rect.width() - 20.0).min(520.0);
        let bar = Rect::from_min_size(
            Pos2::new(rect.center().x - w / 2.0, rect.bottom() - 62.0),
            Vec2::new(w, 36.0),
        );
        draw::card(&p, bar, th, false);
        // Clicks between the controls must not reach the map.
        ui.interact(bar, Id::new("map-play-bar"), Sense::click_and_drag());
        let play = Rect::from_min_size(bar.min + Vec2::new(6.0, 6.0), Vec2::new(62.0, 24.0));
        let label = if self.play.playing { "Pause" } else { "Play" };
        if draw::button(ui, play, Id::new("map-play"), label, th, Btn::Normal).clicked() {
            self.toggle_play();
        }
        let tw = 158.0;
        let sr = Rect::from_min_max(
            Pos2::new(play.right() + 8.0, bar.top() + 7.0),
            Pos2::new(bar.right() - tw - 6.0, bar.bottom() - 7.0),
        );
        let mut v = self.scrub_value();
        if draw::slider(ui, sr, Id::new("map-scrub"), &mut v, th) {
            self.scrub(v);
        }
        let lr = Rect::from_min_max(Pos2::new(bar.right() - tw, bar.top()), bar.max);
        text(
            &p,
            lr.left_center(),
            Align2::LEFT_CENTER,
            &draw::fit(&p, &self.radar_label(), 12.0, false, tw - 8.0),
            12.0,
            ink(th),
            false,
            th.shadow,
        );
        crate::glossary::zone(lr, "radar_time");
    }

    fn controls(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        th: &Theme,
        markers: &[Marker],
        events: &[&Event],
        layers: &mut Layers,
    ) -> bool {
        let pw = 284.0;
        let panel = Rect::from_min_size(rect.min + Vec2::new(10.0, 10.0), Vec2::new(pw, 36.0));
        let p = ui.painter().with_clip_rect(rect);
        draw::card(&p, panel, th, false);
        let y = panel.top() + 6.0;
        let mut x = panel.left() + 6.0;
        let mut btn = |ui: &mut Ui, w: f32, label: &str, id: &str| {
            let r = Rect::from_min_size(Pos2::new(x, y), Vec2::new(w, 24.0));
            x += w + 4.0;
            draw::button(ui, r, Id::new(id), label, th, Btn::Normal).clicked()
        };
        if btn(ui, 28.0, "+", "map-zoom-in") {
            self.zoom_at(rect, None, 1.0);
        }
        if btn(ui, 28.0, "−", "map-zoom-out") {
            self.zoom_at(rect, None, -1.0);
        }
        if btn(ui, 84.0, "Fit places", "map-fit") {
            self.fit(rect, markers);
        }
        if btn(ui, 84.0, "Fit events", "map-fit-ev") {
            let pts: Vec<Vec2> = events
                .iter()
                .filter_map(|e| e.latest())
                .map(|f| to_world(f.lat, f.lon))
                .collect();
            if !layers.events {
                layers.events = true;
            }
            self.fit_world(rect, &pts);
        }

        let lr = Rect::from_min_size(Pos2::new(x, y), Vec2::new(28.0, 24.0));
        let locate =
            draw::icon_button(ui, lr, Id::new("map-here"), "", draw::Icon::Locate, th).clicked();
        crate::glossary::zone(lr, "map_here");

        // Layers card
        let tc = ink(th);
        let lc = Rect::from_min_size(
            Pos2::new(panel.left(), panel.bottom() + 6.0),
            Vec2::new(pw, 56.0),
        );
        draw::card(&p, lc, th, false);
        let ly = lc.top() + 6.0;
        draw::checkbox(
            ui,
            Pos2::new(lc.left() + 8.0, ly),
            Id::new("map-radar"),
            "Radar",
            &mut self.radar,
            th,
        );
        if self.radar {
            let lr = text(
                &p,
                Pos2::new(lc.left() + 78.0, ly + 9.0),
                Align2::LEFT_CENTER,
                "Opacity",
                11.5,
                tc,
                false,
                th.shadow,
            );
            crate::glossary::zone(lr, "radar_opacity");
            let sr = Rect::from_min_max(
                Pos2::new(lr.right() + 4.0, ly - 1.0),
                Pos2::new(lc.right() - 42.0, ly + 21.0),
            );
            let mut v = (layers.radar_opacity.clamp(10, 100) as f32 - 10.0) / 90.0;
            if draw::slider(ui, sr, Id::new("map-radar-opacity"), &mut v, th) {
                layers.radar_opacity = (10.0 + v * 90.0).round() as u32;
            }
            text(
                &p,
                Pos2::new(lc.right() - 8.0, ly + 9.0),
                Align2::RIGHT_CENTER,
                &format!("{}%", layers.radar_opacity),
                11.5,
                tc,
                false,
                th.shadow,
            );
        }
        let ev_label = if layers.events {
            format!("Natural events ({})", events.len())
        } else {
            "Natural events".to_string()
        };
        draw::checkbox(
            ui,
            Pos2::new(lc.left() + 8.0, ly + 24.0),
            Id::new("map-events"),
            &ev_label,
            &mut layers.events,
            th,
        );
        let panel = lc;

        if self.radar {
            // dBZ-style colour legend
            let lr = Rect::from_min_size(
                Pos2::new(panel.left(), panel.bottom() + 6.0),
                Vec2::new(pw, 30.0),
            );
            draw::card(&p, lr, th, false);
            let bar = Rect::from_min_size(lr.min + Vec2::new(46.0, 9.0), Vec2::new(180.0, 10.0));
            draw::hgrad(
                &p,
                bar,
                &[
                    (0.0, hex(0x9BE7A0)),
                    (0.25, hex(0x1FAF3A)),
                    (0.5, hex(0xF4E21A)),
                    (0.75, hex(0xF0821E)),
                    (1.0, hex(0xD8141F)),
                ],
            );
            let tc = ink(th);
            text(
                &p,
                Pos2::new(lr.left() + 8.0, bar.center().y),
                Align2::LEFT_CENTER,
                "Light",
                11.0,
                tc,
                false,
                th.shadow,
            );
            text(
                &p,
                Pos2::new(bar.right() + 6.0, bar.center().y),
                Align2::LEFT_CENTER,
                "Heavy",
                11.0,
                tc,
                false,
                th.shadow,
            );
            p.rect_stroke(
                bar,
                0,
                Stroke::new(1.0_f32, rgba(0x000000, 80)),
                egui::StrokeKind::Inside,
            );
            let note = "Radar: US, Canada, Germany";
            text(
                &p,
                Pos2::new(lr.left() + 8.0, lr.bottom() + 12.0),
                Align2::LEFT_CENTER,
                note,
                11.0,
                Color32::BLACK,
                true,
                Some(rgba(0xFFFFFF, 220)),
            );
        }
        locate
    }
}

impl MapState {
    /// Screen positions for a list of (lat, lon), split where a path crosses
    /// the antimeridian so it is not drawn across the whole map.
    fn screen_runs(&self, rect: Rect, pts: impl Iterator<Item = (f64, f64)>) -> Vec<Vec<Pos2>> {
        let mut runs: Vec<Vec<Pos2>> = vec![Vec::new()];
        let mut last_lon: Option<f64> = None;
        for (lat, lon) in pts {
            if let Some(l) = last_lon {
                if (lon - l).abs() > 180.0 {
                    runs.push(Vec::new());
                }
            }
            last_lon = Some(lon);
            if let Some(r) = runs.last_mut() {
                r.push(self.to_screen(rect, to_world(lat, lon)));
            }
        }
        runs.retain(|r| !r.is_empty());
        runs
    }

    fn event_paths(&self, p: &egui::Painter, rect: Rect, events: &[&Event]) {
        let view = rect.expand(40.0);
        for e in events {
            let col = crate::icons::event_color(&e.category);
            let sel = self.selected_event.as_deref() == Some(e.id.as_str());
            if e.outline.len() >= 3 {
                for run in self.screen_runs(rect, e.outline.iter().copied()) {
                    if run.len() < 3 || !run.iter().any(|q| view.contains(*q)) {
                        continue;
                    }
                    let (w, a): (f32, u8) = if sel { (2.5, 230) } else { (1.5, 170) };
                    p.add(egui::Shape::closed_line(
                        run,
                        Stroke::new(
                            w,
                            Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), a),
                        ),
                    ));
                }
            }
            if e.fixes.len() > 1 {
                for run in self.screen_runs(rect, e.fixes.iter().map(|f| (f.lat, f.lon))) {
                    if !run.iter().any(|q| view.contains(*q)) {
                        continue;
                    }
                    // Storm tracks are the main story; other paths (drifting
                    // icebergs) are drawn lighter so they do not dominate.
                    let storm = e.category == "severeStorms";
                    let w: f32 = match (sel, storm) {
                        (true, _) => 3.0,
                        (false, true) => 2.0,
                        (false, false) => 1.2,
                    };
                    let col = if storm || sel {
                        col
                    } else {
                        Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), 140)
                    };
                    if run.len() > 1 {
                        if storm || sel {
                            p.add(egui::Shape::line(
                                run.clone(),
                                Stroke::new(w + 2.0, rgba(0xFFFFFF, 150)),
                            ));
                        }
                        p.add(egui::Shape::line(run.clone(), Stroke::new(w, col)));
                    }
                    if (self.zoom >= 4.0 && storm) || sel {
                        for q in &run {
                            p.circle_filled(*q, w + 0.5, col);
                            p.circle_stroke(*q, w + 0.5, Stroke::new(1.0_f32, Color32::WHITE));
                        }
                    }
                }
            }
        }
    }

    fn event_markers(
        &mut self,
        ui: &mut Ui,
        p: &egui::Painter,
        rect: Rect,
        th: &Theme,
        events: &[&Event],
        units: Units,
    ) -> Option<Action> {
        let size = if self.zoom < 4.0 {
            14.0
        } else if self.zoom < 6.0 {
            18.0
        } else {
            22.0
        };
        let mut action = None;
        let mut picked: Option<String> = None;
        let mut sel_pos = None;
        // Ongoing events on top of ended ones.
        let mut order: Vec<&&Event> = events.iter().collect();
        order.sort_by_key(|e| e.is_open());
        for e in order {
            let Some(f) = e.latest() else { continue };
            let at = self.to_screen(rect, to_world(f.lat, f.lon));
            if !rect.expand(size).contains(at) {
                continue;
            }
            let sel = self.selected_event.as_deref() == Some(e.id.as_str());
            if sel {
                sel_pos = Some(at);
                continue;
            }
            let resp = ui.interact(
                Rect::from_center_size(at, Vec2::splat(size)),
                Id::new(("map-ev", e.id.as_str())),
                Sense::click(),
            );
            if !e.is_open() {
                p.circle_filled(at, size / 2.0 + 1.0, rgba(0xFFFFFF, 120));
            }
            crate::icons::event_icon(
                p,
                at,
                if resp.hovered() { size + 4.0 } else { size },
                &e.category,
            );
            if resp.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                let tip = e.title.clone();
                resp.clone().on_hover_text(tip);
            }
            if resp.clicked() {
                picked = Some(e.id.clone());
            }
        }
        // Selected event last: bigger, with a ring and an info card.
        if let (Some(at), Some(e)) = (
            sel_pos,
            self.selected_event
                .as_deref()
                .and_then(|id| events.iter().find(|e| e.id == id)),
        ) {
            let s = size + 10.0;
            p.circle_filled(at, s / 2.0 + 4.0, rgba(0xFFFFFF, 200));
            p.circle_stroke(at, s / 2.0 + 4.0, Stroke::new(2.0_f32, th.hot));
            crate::icons::event_icon(p, at, s, &e.category);
            let tc = ink(th);
            let dc = if th.style == Style::Broadcast {
                th.dim
            } else {
                hex(0x555555)
            };
            let mut sub = vec![
                e.category_name().to_string(),
                crate::events::day(e.updated()),
            ];
            if let Some(sz) = crate::events::size_text(e, units) {
                sub.push(sz);
            }
            if !e.is_open() {
                sub.push("ended".into());
            }
            let sub = sub.join(" · ");
            let w = (draw::text_width(p, &e.title, 12.5, true)
                .max(draw::text_width(p, &sub, 11.5, false))
                + 24.0)
                .clamp(180.0, 320.0);
            let mut card =
                Rect::from_min_size(at + Vec2::new(-w / 2.0, s / 2.0 + 10.0), Vec2::new(w, 76.0));
            if card.bottom() > rect.bottom() - 22.0 {
                card = card.translate(Vec2::new(0.0, -(card.height() + s + 20.0)));
            }
            let dx = (rect.left() + 4.0 - card.left()).max(0.0)
                + (rect.right() - 4.0 - card.right()).min(0.0);
            card = card.translate(Vec2::new(dx, 0.0));
            draw::card(p, card, th, false);
            text(
                p,
                card.min + Vec2::new(10.0, 16.0),
                Align2::LEFT_CENTER,
                &draw::fit(p, &e.title, 12.5, true, w - 20.0),
                12.5,
                tc,
                true,
                th.shadow,
            );
            text(
                p,
                card.min + Vec2::new(10.0, 34.0),
                Align2::LEFT_CENTER,
                &draw::fit(p, &sub, 11.5, false, w - 20.0),
                11.5,
                dc,
                false,
                th.shadow,
            );
            let br = Rect::from_min_size(
                Pos2::new(card.left() + 10.0, card.bottom() - 30.0),
                Vec2::new(92.0, 22.0),
            );
            if draw::button(
                ui,
                br,
                Id::new("map-ev-details"),
                "Details…",
                th,
                Btn::Normal,
            )
            .clicked()
            {
                action = Some(Action::EventDetails(e.id.clone()));
            }
            let cr = br.translate(Vec2::new(100.0, 0.0));
            if draw::button(ui, cr, Id::new("map-ev-close"), "Close", th, Btn::Normal).clicked() {
                picked = Some(String::new());
            }
            // Keep clicks on the card from reaching the map.
            ui.interact(card, Id::new("map-ev-card"), Sense::click());
        }
        if let Some(id) = picked {
            self.selected_event = (!id.is_empty()).then_some(id);
        }
        action
    }
}

/// Draw one location marker; returns an action when clicked.
fn marker(
    ui: &mut Ui,
    p: &egui::Painter,
    at: Pos2,
    m: &Marker,
    b: Option<Brief>,
    th: &Theme,
    i: usize,
    on_dot: bool,
) -> Option<Action> {
    let name = m
        .place
        .name
        .split(',')
        .next()
        .unwrap_or("")
        .trim()
        .to_string();
    let name = draw::fit(p, &name, 11.5, true, 110.0);
    let temp = b
        .and_then(|b| b.temp)
        .map(|t| crate::views::temp(Some(t)))
        .unwrap_or_else(|| "…".into());
    let w = draw::text_width(p, &name, 11.5, true)
        .max(draw::text_width(p, &temp, 16.0, true) + 34.0)
        + 18.0;
    let card = Rect::from_min_size(at - Vec2::new(w / 2.0, 62.0), Vec2::new(w, 50.0));
    let resp = ui.interact(
        card.union(Rect::from_center_size(at, Vec2::splat(12.0))),
        Id::new(("map-marker", i)),
        Sense::click(),
    );
    let current = m.kind == MarkerKind::Current;
    // Pointer
    p.add(egui::Shape::convex_polygon(
        vec![
            Pos2::new(at.x - 7.0, card.bottom() - 1.0),
            Pos2::new(at.x + 7.0, card.bottom() - 1.0),
            at,
        ],
        if current { th.hot } else { th.card_border },
        Stroke::NONE,
    ));
    draw::card(p, card, th, current || resp.hovered());
    let tc = ink(th);
    if let Some(b) = b {
        draw::weather_icon(
            p,
            Pos2::new(card.left() + 18.0, card.top() + 18.0),
            28.0,
            b.code,
            b.is_day,
        );
    }
    text(
        p,
        Pos2::new(card.left() + 36.0, card.top() + 18.0),
        Align2::LEFT_CENTER,
        &temp,
        16.0,
        tc,
        true,
        th.shadow,
    );
    let badge = match m.kind {
        MarkerKind::Home => Some(draw::Icon::Home),
        MarkerKind::Favorite => Some(draw::Icon::Star(true)),
        MarkerKind::Here => Some(draw::Icon::Locate),
        MarkerKind::Current => None,
    };
    let mut nx = card.left() + 8.0;
    if let Some(icon) = badge {
        draw::draw_icon(
            p,
            Pos2::new(nx + 6.0, card.bottom() - 11.0),
            12.0,
            icon,
            th.face,
        );
        nx += 15.0;
    }
    text(
        p,
        Pos2::new(nx, card.bottom() - 11.0),
        Align2::LEFT_CENTER,
        &name,
        11.5,
        tc,
        true,
        th.shadow,
    );
    if !on_dot {
        p.circle_filled(at, 4.0, if current { th.hot } else { th.accent });
        p.circle_stroke(at, 4.0, Stroke::new(1.5_f32, Color32::WHITE));
    }
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    (resp.clicked() && !current).then(|| Action::Go(m.place.clone()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Premultiplied "source over" of a radar texel through the tint, as
    /// both egui's painter and the native rasterizer do it.
    fn over(texel: Color32, tint: Color32, dst: [f32; 3]) -> [f32; 3] {
        let k = |c: u8, t: u8| c as f32 * t as f32 / 255.0;
        let a = k(texel.a(), tint.a()) / 255.0;
        [
            k(texel.r(), tint.r()) + dst[0] * (1.0 - a),
            k(texel.g(), tint.g()) + dst[1] * (1.0 - a),
            k(texel.b(), tint.b()) + dst[2] * (1.0 - a),
        ]
    }

    #[test]
    fn radar_opacity_mixes_with_the_map() {
        // Bright green rain over a grey map at 50%: an even mix, not washed out.
        let rain = Color32::from_rgb(0, 220, 0);
        let map = [200.0, 200.0, 200.0];
        let out = over(rain, radar_tint(50), map);
        for (o, want) in out.iter().zip([100.0, 210.0, 100.0]) {
            assert!((o - want).abs() < 2.0, "{out:?}");
        }
        // The old tint over-brightened the radar.
        let old = over(rain, Color32::from_white_alpha(128), map);
        assert!(old[1] > 240.0, "{old:?}");
        assert_eq!(radar_tint(100), Color32::WHITE);
    }

    fn key(layer: Layer, when: When) -> Key {
        Key {
            layer,
            z: 5,
            x: 16,
            y: 10,
            when,
        }
    }

    /// 2026-12-23 14:20 UTC in minutes since 1970.
    const T: u32 = (20810 * 24 + 14) * 60 + 20;

    #[test]
    fn radar_frames_have_the_times_each_service_expects() {
        let past = |l| url(key(l, When::At(T)));
        assert!(past(Layer::Nexrad).contains("n0q-t.cgi?"));
        assert!(past(Layer::Nexrad).ends_with("&TIME=2026-12-23T14:20:00Z"));
        // Canada has pictures at :00, :06, :12, :18, ...
        assert!(past(Layer::Eccc).ends_with("&TIME=2026-12-23T14:18:00Z"));
        assert!(past(Layer::Dwd).ends_with("&TIME=2026-12-23T14:20:00Z"));
        for l in Layer::RADAR {
            assert!(!url(key(l, When::Live(1))).contains("TIME="));
        }
    }

    #[test]
    fn timeline_covers_two_hours_of_published_frames() {
        for now in T..T + 30 {
            let t = timeline(now);
            assert!(t.windows(2).all(|w| w[1] - w[0] == FRAME_STEP));
            assert!(t.iter().all(|m| m % FRAME_STEP == 0));
            assert!((PUBLISH_DELAY..PUBLISH_DELAY + FRAME_STEP).contains(&(now - t[11])));
            assert!(now - t[0] < 180);
        }
    }

    #[test]
    fn playback_waits_for_frames_then_skips_slow_ones() {
        let times = timeline(T);
        let mut p = Playback::new();
        let t0 = p.due;
        // Paused: nothing moves.
        p.advance(t0 + FRAME_TIME, &times, |_| true);
        assert_eq!(p.index(&times), PAST_FRAMES);
        p.playing = true;
        // From the live picture the loop starts at the oldest frame.
        p.advance(t0, &times, |_| true);
        assert_eq!(p.index(&times), 0);
        assert_eq!(p.due, t0 + FRAME_TIME);
        p.advance(t0, &times, |_| true);
        assert_eq!(p.index(&times), 0, "not due yet");
        // Frame 1 is loading: wait, then go on to the next one that is ready.
        let t1 = p.due;
        p.advance(t1, &times, |i| i != 1);
        assert_eq!(p.index(&times), 0);
        p.advance(t1 + FRAME_PATIENCE * 2, &times, |i| i > 3);
        assert_eq!(p.index(&times), 4);
        // The newest picture is held longer.
        p.select(PAST_FRAMES - 1, &times);
        let t2 = p.due;
        p.advance(t2, &times, |_| true);
        assert_eq!((p.pos, p.due), (None, t2 + LAST_FRAME_TIME));
    }

    #[test]
    fn scrubbing_pauses_and_keeps_the_slider_where_it_is() {
        let mut m = MapState::new();
        m.toggle_play();
        assert!(m.radar_status().playing);
        m.scrub(0.26);
        assert!(!m.radar_status().playing);
        assert_eq!(m.radar_status().index, 3);
        assert_eq!(m.scrub_value(), 0.26);
        m.scrub(1.0);
        assert_eq!(m.radar_status().age, None);
        assert_eq!(m.radar_label(), "Latest");
    }

    #[test]
    fn mercator_round_trip() {
        let w = to_world(0.0, 0.0);
        assert!((w.x - 0.5).abs() < 1e-6 && (w.y - 0.5).abs() < 1e-6);
        let (lon, lat) = tile_lonlat(1, 1, 1);
        assert!((lon - 0.0).abs() < 1e-9 && lat.abs() < 1e-9);
    }

    #[test]
    fn coverage_filters_tiles() {
        // z=5 tile over Kansas is NEXRAD territory, not DWD.
        let w = to_world(38.5, -98.0);
        let (x, y) = ((w.x * 32.0) as u32, (w.y * 32.0) as u32);
        assert!(intersects(Layer::Nexrad, 5, x, y));
        assert!(!intersects(Layer::Dwd, 5, x, y));
    }

    #[test]
    fn transparent_png_is_dropped() {
        let mut bytes = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut bytes, 2, 2);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            enc.write_header()
                .unwrap()
                .write_image_data(&[0u8; 16])
                .unwrap();
        }
        assert!(decode_png(&bytes, Layer::Base).unwrap().is_none());
    }
}

/// Text colour on map cards: the theme's own text for broadcast and System
/// (dark mode) looks, black on the light retro cards.
fn ink(th: &Theme) -> Color32 {
    if th.style == Style::Broadcast || th.group == "System" {
        th.text
    } else {
        Color32::BLACK
    }
}

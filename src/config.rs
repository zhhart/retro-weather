//! Tiny key=value config file for the home location, favourites and preferences.
//!
//! Known keys map to struct fields. `favorite=` lines may repeat. Any other key
//! (for example the GUI's `gui.*` settings) is kept in `extra` and written back
//! unchanged, so the CLI and GUI never erase each other's settings.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq)]
pub struct Favorite {
    pub name: String,
    pub lat: f64,
    pub lon: f64,
    pub country_code: Option<String>,
}

impl Favorite {
    /// Serialised as `lat;lon;country_code;name` (name last, so it may contain ';' or ',').
    pub fn encode(&self) -> String {
        format!(
            "{};{};{};{}",
            self.lat,
            self.lon,
            self.country_code.clone().unwrap_or_default(),
            self.name
        )
    }
    pub fn decode(s: &str) -> Option<Favorite> {
        let mut it = s.splitn(4, ';');
        let lat = it.next()?.trim().parse().ok()?;
        let lon = it.next()?.trim().parse().ok()?;
        let cc = it.next()?.trim();
        let name = it.next()?.trim().to_string();
        Some(Favorite {
            name,
            lat,
            lon,
            country_code: (!cc.is_empty()).then(|| cc.to_string()),
        })
    }
}

#[derive(Debug, Default, Clone)]
pub struct Config {
    /// Home location.
    pub name: Option<String>,
    pub lat: Option<f64>,
    pub lon: Option<f64>,
    pub country_code: Option<String>,
    pub units: Option<String>,
    /// Forecast source for US places ("open-meteo" or "nws").
    pub us_source: Option<String>,
    pub clock: Option<String>,
    pub theme: Option<String>,
    pub favorites: Vec<Favorite>,
    pub extra: BTreeMap<String, String>,
}

pub fn path() -> Option<PathBuf> {
    let base = if cfg!(windows) {
        std::env::var_os("APPDATA").map(PathBuf::from)
    } else if cfg!(target_os = "macos") {
        std::env::var_os("HOME")
            .map(|h| PathBuf::from(h).join("Library").join("Application Support"))
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
    };
    base.map(|b| b.join("weather-cli").join("config"))
}

/// Directory for disposable cached data (map tiles).
pub fn cache_dir() -> Option<PathBuf> {
    let base = if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
    } else if cfg!(target_os = "macos") {
        std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Library").join("Caches"))
    } else {
        std::env::var_os("XDG_CACHE_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))
    };
    base.map(|b| b.join("weather-cli"))
}

impl Config {
    pub fn load() -> Config {
        let mut c = Config::default();
        let Some(p) = path() else { return c };
        let Ok(text) = fs::read_to_string(p) else {
            return c;
        };
        c.parse(&text);
        c
    }

    fn parse(&mut self, text: &str) {
        for line in text.lines() {
            let line = line.trim();
            if line.starts_with('#') {
                continue;
            }
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            let v = v.trim().to_string();
            match k.trim() {
                "name" => self.name = Some(v),
                "lat" => self.lat = v.parse().ok(),
                "lon" => self.lon = v.parse().ok(),
                "country_code" => self.country_code = Some(v),
                "units" => self.units = Some(v),
                "us_source" => self.us_source = Some(v),
                "clock" => self.clock = Some(v),
                "theme" => self.theme = Some(v),
                "favorite" => {
                    if let Some(f) = Favorite::decode(&v) {
                        self.favorites.push(f);
                    }
                }
                other => {
                    self.extra.insert(other.to_string(), v);
                }
            }
        }
    }

    fn serialize(&self) -> String {
        let mut s = String::from("# weather-cli configuration\n");
        let mut put = |k: &str, v: Option<String>| {
            if let Some(v) = v {
                // Values are single-line by construction; strip newlines defensively.
                s.push_str(&format!("{k}={}\n", v.replace(['\n', '\r'], " ")));
            }
        };
        put("name", self.name.clone());
        put("lat", self.lat.map(|v| v.to_string()));
        put("lon", self.lon.map(|v| v.to_string()));
        put("country_code", self.country_code.clone());
        put("units", self.units.clone());
        put("us_source", self.us_source.clone());
        put("clock", self.clock.clone());
        put("theme", self.theme.clone());
        for f in &self.favorites {
            put("favorite", Some(f.encode()));
        }
        for (k, v) in &self.extra {
            put(k, Some(v.clone()));
        }
        s
    }

    pub fn save(&self) -> Result<PathBuf, String> {
        let p = path().ok_or("cannot determine config directory")?;
        if let Some(dir) = p.parent() {
            fs::create_dir_all(dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
        }
        fs::write(&p, self.serialize())
            .map_err(|e| format!("cannot write {}: {e}", p.display()))?;
        Ok(p)
    }

    /// Change one of the `extra` keys in the file and nothing else, so a
    /// background save cannot undo what another program has just written there.
    pub fn save_extra(key: &str, value: &str) -> Result<(), String> {
        let p = path().ok_or("cannot determine config directory")?;
        let mut c = Config::default();
        match fs::read_to_string(&p) {
            Ok(text) => c.parse(&text),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("cannot read {}: {e}", p.display())),
        }
        c.extra.insert(key.to_string(), value.to_string());
        c.save().map(|_| ())
    }

    pub fn home(&self) -> Option<Favorite> {
        Some(Favorite {
            name: self.name.clone().unwrap_or_else(|| "Home".into()),
            lat: self.lat?,
            lon: self.lon?,
            country_code: self.country_code.clone(),
        })
    }

    pub fn set_home(&mut self, f: Option<&Favorite>) {
        self.name = f.map(|f| f.name.clone());
        self.lat = f.map(|f| f.lat);
        self.lon = f.map(|f| f.lon);
        self.country_code = f.and_then(|f| f.country_code.clone());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_keeps_favorites_and_unknown_keys() {
        let mut c = Config::default();
        c.name = Some("Austin, Texas, United States".into());
        c.lat = Some(30.27);
        c.lon = Some(-97.74);
        c.favorites.push(Favorite {
            name: "Paris; Île-de-France, France".into(),
            lat: 48.85,
            lon: 2.35,
            country_code: Some("FR".into()),
        });
        c.extra.insert("gui.volume".into(), "70".into());
        let mut d = Config::default();
        d.parse(&c.serialize());
        assert_eq!(d.name, c.name);
        assert_eq!(d.favorites, c.favorites);
        assert_eq!(d.extra.get("gui.volume").map(String::as_str), Some("70"));
    }
}

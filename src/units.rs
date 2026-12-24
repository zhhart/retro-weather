//! Units of measurement, chosen separately for each kind of value.
//!
//! In the config file `units=imperial|metric` is the base, and `unit.<kind>`
//! lines hold only what differs from it. Older versions ignore those lines
//! and simply use the base.

use crate::api::{Forecast, Num};
use crate::config::Config;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Temp {
    F,
    C,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Wind {
    Mph,
    Kmh,
    Ms,
    Knots,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Pressure {
    InHg,
    Hpa,
    MmHg,
}

/// Rain amounts; snow follows as inches or centimetres.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Rain {
    Inch,
    Mm,
}

/// Visibility, distances to events, and burned or flooded areas.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Distance {
    Mile,
    Km,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Units {
    pub temp: Temp,
    pub wind: Wind,
    pub pressure: Pressure,
    pub rain: Rain,
    pub distance: Distance,
}

/// One kind of measurement, for building settings pages.
pub struct Kind {
    /// Key in the config file, after "unit.".
    pub key: &'static str,
    pub title: &'static str,
    /// (config id, label)
    pub choices: &'static [(&'static str, &'static str)],
}

const TEMPS: [Temp; 2] = [Temp::F, Temp::C];
const WINDS: [Wind; 4] = [Wind::Mph, Wind::Kmh, Wind::Ms, Wind::Knots];
const PRESSURES: [Pressure; 3] = [Pressure::InHg, Pressure::Hpa, Pressure::MmHg];
const RAINS: [Rain; 2] = [Rain::Inch, Rain::Mm];
const DISTANCES: [Distance; 2] = [Distance::Mile, Distance::Km];

/// In the order of `Units::get` and `Units::set`.
pub const KINDS: [Kind; 5] = [
    Kind {
        key: "temperature",
        title: "Temperature",
        choices: &[("f", "Fahrenheit (°F)"), ("c", "Celsius (°C)")],
    },
    Kind {
        key: "wind",
        title: "Wind speed",
        choices: &[
            ("mph", "Miles per hour (mph)"),
            ("kmh", "Kilometers per hour (km/h)"),
            ("ms", "Meters per second (m/s)"),
            ("kn", "Knots (kn)"),
        ],
    },
    Kind {
        key: "pressure",
        title: "Air pressure",
        choices: &[
            ("inhg", "Inches (inHg)"),
            ("hpa", "Hectopascals (hPa)"),
            ("mmhg", "Millimeters (mmHg)"),
        ],
    },
    Kind {
        key: "rain",
        title: "Rain and snow",
        choices: &[("in", "Inches (in)"), ("mm", "Millimeters, snow in cm")],
    },
    Kind {
        key: "distance",
        title: "Distance",
        choices: &[("mi", "Miles (mi)"), ("km", "Kilometers (km)")],
    },
];

impl Units {
    pub const IMPERIAL: Units = Units {
        temp: Temp::F,
        wind: Wind::Mph,
        pressure: Pressure::InHg,
        rain: Rain::Inch,
        distance: Distance::Mile,
    };
    pub const METRIC: Units = Units {
        temp: Temp::C,
        wind: Wind::Kmh,
        pressure: Pressure::Hpa,
        rain: Rain::Mm,
        distance: Distance::Km,
    };

    pub fn preset(imperial: bool) -> Units {
        if imperial {
            Units::IMPERIAL
        } else {
            Units::METRIC
        }
    }

    /// Index of the choice for `KINDS[kind]`.
    pub fn get(&self, kind: usize) -> usize {
        fn at<T: PartialEq>(all: &[T], v: T) -> usize {
            all.iter().position(|x| *x == v).unwrap_or(0)
        }
        match kind {
            0 => at(&TEMPS, self.temp),
            1 => at(&WINDS, self.wind),
            2 => at(&PRESSURES, self.pressure),
            3 => at(&RAINS, self.rain),
            _ => at(&DISTANCES, self.distance),
        }
    }

    /// Choose `KINDS[kind].choices[i]`; an index out of range is ignored.
    pub fn set(&mut self, kind: usize, i: usize) {
        fn put<T: Copy>(slot: &mut T, all: &[T], i: usize) {
            if let Some(v) = all.get(i) {
                *slot = *v;
            }
        }
        match kind {
            0 => put(&mut self.temp, &TEMPS, i),
            1 => put(&mut self.wind, &WINDS, i),
            2 => put(&mut self.pressure, &PRESSURES, i),
            3 => put(&mut self.rain, &RAINS, i),
            _ => put(&mut self.distance, &DISTANCES, i),
        }
    }

    /// The user's choice, or None if they have not made one.
    pub fn from_config(c: &Config) -> Option<Units> {
        let mut u = Units::preset(c.units.as_deref()? == "imperial");
        for (k, kind) in KINDS.iter().enumerate() {
            let id = c.extra.get(&format!("unit.{}", kind.key));
            if let Some(i) = id.and_then(|v| kind.choices.iter().position(|c| c.0 == v)) {
                u.set(k, i);
            }
        }
        Some(u)
    }

    pub fn store(this: Option<Units>, c: &mut Config) {
        c.units = this.map(|u| if u.fahrenheit() { "imperial" } else { "metric" }.to_string());
        for (k, kind) in KINDS.iter().enumerate() {
            let key = format!("unit.{}", kind.key);
            match this {
                Some(u) if u.get(k) != Units::preset(u.fahrenheit()).get(k) => {
                    c.extra.insert(key, kind.choices[u.get(k)].0.to_string());
                }
                _ => {
                    c.extra.remove(&key);
                }
            }
        }
    }

    pub fn fahrenheit(&self) -> bool {
        self.temp == Temp::F
    }

    /// "F" or "C".
    pub fn temp_letter(&self) -> &'static str {
        if self.fahrenheit() {
            "F"
        } else {
            "C"
        }
    }

    /// A temperature in these units, in degrees Celsius.
    pub fn celsius(&self, v: f64) -> f64 {
        if self.fahrenheit() {
            (v - 32.0) * 5.0 / 9.0
        } else {
            v
        }
    }

    pub fn from_celsius(&self, c: f64) -> f64 {
        if self.fahrenheit() {
            c * 1.8 + 32.0
        } else {
            c
        }
    }

    pub fn wind_label(&self) -> &'static str {
        match self.wind {
            Wind::Mph => "mph",
            Wind::Kmh => "km/h",
            Wind::Ms => "m/s",
            Wind::Knots => "kn",
        }
    }

    /// How many km/h one unit of wind speed is.
    fn wind_kmh(&self) -> f64 {
        match self.wind {
            Wind::Mph => 1.609_344,
            Wind::Kmh => 1.0,
            Wind::Ms => 3.6,
            Wind::Knots => 1.852,
        }
    }

    pub fn wind_from_kmh(&self, kmh: f64) -> f64 {
        kmh / self.wind_kmh()
    }

    pub fn wind_to_kmh(&self, v: f64) -> f64 {
        v * self.wind_kmh()
    }

    /// Just the number of a wind speed that is already in these units.
    pub fn wind_number(&self, v: f64) -> String {
        // 1 m/s is over 2 mph: whole numbers would be too coarse.
        if self.wind == Wind::Ms && v < 9.95 {
            format!("{v:.1}")
        } else {
            format!("{v:.0}")
        }
    }

    pub fn wind_text(&self, v: f64) -> String {
        format!("{} {}", self.wind_number(v), self.wind_label())
    }

    pub fn pressure_text(&self, hpa: f64) -> String {
        match self.pressure {
            Pressure::InHg => format!("{:.2} inHg", hpa * 0.029_53),
            Pressure::Hpa => format!("{hpa:.0} hPa"),
            Pressure::MmHg => format!("{:.0} mmHg", hpa * 0.750_062),
        }
    }

    pub fn inches(&self) -> bool {
        self.rain == Rain::Inch
    }

    pub fn rain_from_mm(&self, mm: f64) -> f64 {
        if self.inches() {
            mm / 25.4
        } else {
            mm
        }
    }

    /// Snow depth in inches or centimetres.
    pub fn snow_from_mm(&self, mm: f64) -> f64 {
        if self.inches() {
            mm / 25.4
        } else {
            mm / 10.0
        }
    }

    /// Rain amount that is already in these units.
    pub fn rain_text(&self, v: f64) -> String {
        if self.inches() {
            format!("{v:.2} in")
        } else {
            format!("{v:.1} mm")
        }
    }

    /// Snow amount that is already in these units.
    pub fn snow_text(&self, v: f64) -> String {
        format!("{v:.1} {}", if self.inches() { "in" } else { "cm" })
    }

    pub fn miles(&self) -> bool {
        self.distance == Distance::Mile
    }

    pub fn visibility_text(&self, metres: f64) -> String {
        if self.miles() {
            format!("{:.1} mi", metres / 1609.344)
        } else {
            format!("{:.1} km", metres / 1000.0)
        }
    }

    pub fn elevation_text(&self, metres: f64) -> String {
        if self.miles() {
            format!("{:.0} ft", metres * 3.280_84)
        } else {
            format!("{metres:.0} m")
        }
    }

    /// Open-Meteo request parameters.
    pub fn query(&self) -> [(&'static str, String); 3] {
        let pick = |a: &str| a.to_string();
        [
            (
                "temperature_unit",
                pick(if self.fahrenheit() {
                    "fahrenheit"
                } else {
                    "celsius"
                }),
            ),
            (
                "wind_speed_unit",
                pick(match self.wind {
                    Wind::Mph => "mph",
                    Wind::Kmh => "kmh",
                    Wind::Ms => "ms",
                    Wind::Knots => "kn",
                }),
            ),
            (
                "precipitation_unit",
                pick(if self.inches() { "inch" } else { "mm" }),
            ),
        ]
    }
}

/// Rewrite the numbers of a forecast from one set of units to another.
pub fn convert(f: &mut Forecast, from: Units, to: Units) {
    let temp = |v: &mut Num| *v = v.map(|t| to.from_celsius(from.celsius(t)));
    let wind = |v: &mut Num| *v = v.map(|w| to.wind_from_kmh(from.wind_to_kmh(w)));
    let rain_k = to.rain_from_mm(1.0) / from.rain_from_mm(1.0);
    let snow_k = to.snow_from_mm(1.0) / from.snow_from_mm(1.0);
    let rain = |v: &mut Num| *v = v.map(|r| r * rain_k);
    let snow = |v: &mut Num| *v = v.map(|s| s * snow_k);
    let (c, h, d) = (&mut f.current, &mut f.hourly, &mut f.daily);
    if from.temp != to.temp {
        [
            &mut c.temperature_2m,
            &mut c.apparent_temperature,
            &mut c.dew_point_2m,
        ]
        .into_iter()
        .for_each(temp);
        [
            &mut h.temperature_2m,
            &mut h.apparent_temperature,
            &mut d.temperature_2m_max,
            &mut d.temperature_2m_min,
            &mut d.apparent_temperature_max,
            &mut d.apparent_temperature_min,
        ]
        .into_iter()
        .flatten()
        .for_each(temp);
    }
    if from.wind != to.wind {
        [&mut c.wind_speed_10m, &mut c.wind_gusts_10m]
            .into_iter()
            .for_each(wind);
        [
            &mut h.wind_speed_10m,
            &mut h.wind_gusts_10m,
            &mut d.wind_speed_10m_max,
            &mut d.wind_gusts_10m_max,
        ]
        .into_iter()
        .flatten()
        .for_each(wind);
    }
    if from.rain != to.rain {
        [&mut c.precipitation, &mut c.rain, &mut c.showers]
            .into_iter()
            .for_each(rain);
        [&mut h.precipitation, &mut d.precipitation_sum]
            .into_iter()
            .flatten()
            .for_each(rain);
        snow(&mut c.snowfall);
        [&mut h.snowfall, &mut d.snowfall_sum]
            .into_iter()
            .flatten()
            .for_each(snow);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_loaded_forecast_can_change_units() {
        let json = r#"{"latitude":1,"longitude":1,"timezone":"UTC","current_units":{},
            "current":{"time":"2026-01-01T00:00","temperature_2m":50.0,"wind_speed_10m":10.0,
                "precipitation":1.0,"snowfall":2.0,"pressure_msl":1000.0,"relative_humidity_2m":40.0},
            "hourly":{"time":["2026-01-01T00:00"],"temperature_2m":[32.0],"wind_gusts_10m":[null]},
            "daily":{"time":["2026-01-01"],"temperature_2m_max":[68.0],"precipitation_sum":[0.5],
                "snowfall_sum":[1.0],"wind_speed_10m_max":[20.0]}}"#;
        let mut f: Forecast = serde_json::from_str(json).unwrap();
        let near = |a: Num, b: f64| assert!((a.unwrap() - b).abs() < 1e-3, "{a:?} {b}");
        convert(&mut f, Units::IMPERIAL, Units::METRIC);
        near(f.current.temperature_2m, 10.0);
        near(f.current.wind_speed_10m, 16.0934);
        near(f.current.precipitation, 25.4);
        near(f.current.snowfall, 5.08);
        near(f.current.pressure_msl, 1000.0);
        near(f.current.relative_humidity_2m, 40.0);
        near(f.hourly.temperature_2m[0], 0.0);
        assert_eq!(f.hourly.wind_gusts_10m[0], None);
        near(f.daily.temperature_2m_max[0], 20.0);
        near(f.daily.precipitation_sum[0], 12.7);
        near(f.daily.snowfall_sum[0], 2.54);
        near(f.daily.wind_speed_10m_max[0], 32.1869);
        convert(&mut f, Units::METRIC, Units::IMPERIAL);
        near(f.current.temperature_2m, 50.0);
        near(f.daily.snowfall_sum[0], 1.0);
    }

    #[test]
    fn every_choice_survives_the_config_file() {
        for (k, kind) in KINDS.iter().enumerate() {
            for i in 0..kind.choices.len() {
                for base in [Units::IMPERIAL, Units::METRIC] {
                    let mut u = base;
                    u.set(k, i);
                    assert_eq!(u.get(k), i);
                    let mut c = Config::default();
                    Units::store(Some(u), &mut c);
                    assert_eq!(Units::from_config(&c), Some(u), "{} {i}", kind.key);
                }
            }
        }
    }

    #[test]
    fn presets_leave_no_extra_lines() {
        let mut c = Config::default();
        let mut u = Units::IMPERIAL;
        u.wind = Wind::Knots;
        Units::store(Some(u), &mut c);
        assert_eq!(c.units.as_deref(), Some("imperial"));
        assert_eq!(c.extra.get("unit.wind").map(String::as_str), Some("kn"));
        Units::store(Some(Units::METRIC), &mut c);
        assert_eq!(c.units.as_deref(), Some("metric"));
        assert!(c.extra.is_empty());
        Units::store(None, &mut c);
        assert_eq!(Units::from_config(&c), None);
    }

    #[test]
    fn conversions_and_texts() {
        let u = Units {
            wind: Wind::Ms,
            pressure: Pressure::MmHg,
            ..Units::METRIC
        };
        assert_eq!(u.wind_text(u.wind_from_kmh(18.0)), "5.0 m/s");
        assert_eq!(u.wind_text(u.wind_from_kmh(72.0)), "20 m/s");
        assert_eq!(u.pressure_text(1013.25), "760 mmHg");
        let i = Units::IMPERIAL;
        assert_eq!(i.pressure_text(1013.25), "29.92 inHg");
        assert_eq!(i.visibility_text(16093.44), "10.0 mi");
        assert_eq!(i.rain_text(i.rain_from_mm(12.7)), "0.50 in");
        assert_eq!(i.snow_text(i.snow_from_mm(254.0)), "10.0 in");
        assert_eq!(u.snow_text(u.snow_from_mm(254.0)), "25.4 cm");
        assert!((i.celsius(i.from_celsius(21.5)) - 21.5).abs() < 1e-9);
        assert!((i.wind_to_kmh(i.wind_from_kmh(40.0)) - 40.0).abs() < 1e-9);
    }
}

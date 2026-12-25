//! Plain-language explanations of weather terms, shown as hover tooltips.
//!
//! Views register "hot zones" (screen rect + term key) while painting; after the
//! frame the app checks which zone the pointer rests on and draws the tooltip.

use crate::draw::{self, text};
use crate::theme::{hex, rgba, Style, Theme};
use eframe::egui::{self, Align2, Color32, Id, LayerId, Order, Pos2, Rect, Stroke, Ui, Vec2};
use std::cell::RefCell;

/// (title, explanation)
pub fn lookup(key: &str) -> Option<(&'static str, &'static str)> {
    Some(match key {
        "feels" => ("Feels like", "How the temperature actually feels on your skin. Wind makes cold air feel colder (wind chill), and humidity makes hot air feel hotter (heat index), because they change how quickly your body loses heat."),
        "hilo" => ("High and low", "The warmest and coldest temperatures expected during the day (midnight to midnight, local time). The low often happens around sunrise, the high in mid-afternoon."),
        "temp" => ("Temperature", "Air temperature measured in the shade about 2 m (6 ft) above the ground. Pavement and sunny spots can be much warmer."),
        "dew" => ("Dew point", "The temperature the air would have to cool to for dew or fog to form. It is a good guide to how muggy it feels: below about 55°F (13°C) is comfortable, above 65°F (18°C) feels sticky, and above 70°F (21°C) feels oppressive."),
        "humidity" => ("Relative humidity", "How much water vapour the air holds compared with the most it could hold at the current temperature. At 100% the air is saturated, which is when fog and dew form. The same humidity feels much muggier on a hot day than on a cold one."),
        "pressure" => ("Air pressure", "The weight of the air above you, adjusted to sea level so places can be compared. Falling pressure often means clouds and rain are on the way; rising pressure usually brings clearer, calmer weather. Average is about 29.92 inHg (1013 hPa)."),
        "visibility" => ("Visibility", "How far you can see clearly. Fog, heavy rain, snow, haze and smoke reduce it. Below about 1 mile (1.6 km), driving gets noticeably harder."),
        "clouds" => ("Cloud cover", "The share of the sky covered by cloud: 0% is completely clear and 100% is completely overcast."),
        "uv" => ("UV index", "How strong the sun's sunburn-causing ultraviolet rays are. 0-2 low, 3-5 moderate, 6-7 high, 8-10 very high, 11+ extreme. From 3 upward, health agencies recommend shade, a hat and sunscreen around midday. It can be high even on cool or cloudy days."),
        "wind" => ("Wind", "The average wind speed about 10 m (33 ft) above the ground. Wind direction is where the wind comes FROM: a north wind blows from the north toward the south. The arrow in this app points the way the wind is blowing."),
        "gusts" => ("Wind gusts", "Brief bursts of wind, lasting a few seconds, that are stronger than the average speed. Gusts are what knock over bins and bring down branches."),
        "pop" => ("Chance of precipitation", "The probability that a measurable amount of rain or snow (at least a few hundredths of an inch, or about 0.1 mm) falls at your location during that period. 40% means rain is possible, not that it will rain for 40% of the time."),
        "precip" => ("Precipitation amount", "How much water falls as rain, or as melted snow or ice. As a rough guide, under 0.1 in (2.5 mm) per hour is light rain and over 0.3 in (7.6 mm) per hour is heavy. Snow is usually about 10 times deeper than its water amount."),
        "rain_today" => ("Rain today", "Today's highest chance of rain or snow at any hour, followed by the total amount expected for the whole day."),
        "sun" => ("Sunrise and sunset", "When the top edge of the sun crosses the horizon. It is light for roughly half an hour before sunrise and after sunset (twilight)."),
        "daylight" => ("Daylight", "The time between sunrise and sunset."),
        "moon" => ("Moon phase", "How much of the Moon's face is lit by the sun as seen from Earth. It goes from new moon (dark) to full moon and back about every 29.5 days. This app calculates it; it is not part of the weather data."),
        "range" => ("Temperature range bar", "Each bar spans that day's low to high on a shared scale, so you can compare days at a glance. Colours run from purple and blue (cold) through green and yellow to red (hot)."),
        "conditions" => ("Conditions", "The most significant weather expected for that hour or day, based on weather models. Hover a description for what it means."),
        "us_aqi" => ("US Air Quality Index", "The US EPA's 0-500 scale for air pollution, based on whichever pollutant is worst. 0-50 good, 51-100 moderate, 101-150 unhealthy for sensitive groups (children, older adults, people with asthma or heart disease), 151-200 unhealthy, 201-300 very unhealthy, 301+ hazardous."),
        "eu_aqi" => ("European Air Quality Index", "The European Environment Agency's scale: 0-20 good, 20-40 fair, 40-60 moderate, 60-80 poor, 80-100 very poor, above 100 extremely poor."),
        "pm25" => ("PM2.5 (fine particles)", "Tiny particles 2.5 micrometres across or smaller (about 30 times thinner than a hair) from smoke, vehicle exhaust and industry. They reach deep into the lungs and bloodstream, so they are usually the most important pollutant for health."),
        "pm10" => ("PM10 (coarse particles)", "Particles 10 micrometres across or smaller, such as dust, pollen and mould spores. They irritate the eyes, nose, throat and lungs."),
        "o3" => ("Ozone (O₃)", "Ground-level ozone forms when sunlight reacts with pollution from traffic and industry, so it peaks on hot, sunny afternoons. It irritates the lungs. It is not the same as the protective ozone layer high in the atmosphere."),
        "no2" => ("Nitrogen dioxide (NO₂)", "A gas mainly from vehicle engines and power plants. Levels are highest near busy roads, and it can inflame the airways."),
        "so2" => ("Sulphur dioxide (SO₂)", "A gas from burning coal and oil, and from volcanoes. It can make breathing harder, especially for people with asthma."),
        "co" => ("Carbon monoxide (CO)", "An odourless gas from incomplete burning, such as traffic. Outdoor levels are normally far below harmful amounts; dangerous levels usually occur indoors from faulty heaters or engines."),
        "pollen" => ("Pollen", "Grains released by trees, grasses and weeds, counted per cubic metre of air. High counts trigger hay fever. Pollen forecasts from this source only cover Europe."),
        "who" => ("WHO guideline", "The World Health Organization's 2021 recommended limit for each pollutant. The tick mark in each bar shows that level; green is below it, orange is up to twice it, red is above that."),
        "alerts" => ("Watches, warnings and advisories", "Advisory: weather that is a nuisance and could be hazardous if you are not careful. Watch: conditions are right for dangerous weather to develop, so be prepared. Warning: dangerous weather is happening or about to happen, so take action now."),
        "severity" => ("Alert severity", "How serious the threat to life or property is: Minor, Moderate, Severe (significant threat) or Extreme (extraordinary threat). Set by the National Weather Service."),
        "sky" => ("Sky cover", "Clear: no clouds. Mainly clear: just a few clouds. Partly cloudy: clouds cover roughly a third to a half of the sky. Overcast: the sky is completely covered."),
        "fog" => ("Fog", "A cloud at ground level made of tiny water droplets, cutting visibility to under 1 km (0.6 mi). Freezing fog leaves a coating of ice (rime) on cold surfaces."),
        "drizzle" => ("Drizzle", "Very light precipitation of tiny, closely spaced drops that seem to float rather than fall. It rarely adds up to much but can make roads slick."),
        "freezing" => ("Freezing rain or drizzle", "Rain that falls as liquid but freezes on contact with cold roads, cars, trees and power lines, coating them in ice. It is one of the most dangerous winter conditions for driving and walking."),
        "rain" => ("Rain", "Liquid drops larger than drizzle. Light, moderate and heavy describe how fast it falls."),
        "showers" => ("Showers", "Rain (or snow) that starts and stops suddenly and changes intensity quickly, falling from scattered clouds, often with dry or sunny spells in between."),
        "snow" => ("Snow", "Ice crystals falling as flakes. Snow grains are tiny, flat, white ice particles, like a frozen version of drizzle."),
        "thunder" => ("Thunderstorm", "A storm with lightning and thunder, often with heavy rain, strong gusts and sometimes hail. If you can hear thunder, you are close enough to be struck by lightning, so go indoors."),
        "fav-add" => ("Add to favorites", "Save this place so you can switch back to it from the Places menu."),
        "fav-remove" => ("Remove from favorites", "This place is a favorite. Click to remove it from the Places menu."),
        "my_location" => ("My location", "Show the weather for where you are now. Your computer's location service finds you, and may ask for permission first. If it cannot, the position is estimated from your internet address, which can be off by many miles. Only a position rounded to about 1 km is sent, to look up the place name and forecast."),
        "map_here" => ("My location", "Move the map to where you are now, marked with a blue dot. The pale circle shows how exact the position is. Click the label to open the forecast there."),
        "settings" => ("Settings", "Units, theme, places, notifications, sounds and updates."),
        "refresh" => ("Refresh (F5)", "Download the latest forecast now. The app also refreshes automatically; choose how often in Settings."),
        "ev_wildfires" => ("Wildfire", "An uncontrolled fire burning in forest, grass or brush. The size is the area burned so far, as reported by fire agencies (1 hectare = 2.47 acres; 640 acres = 1 square mile). Smoke can lower air quality hundreds of miles downwind."),
        "ev_storms" => ("Severe storm", "In this feed, mostly tropical cyclones: hurricanes, typhoons and tropical storms. The line on the map is the path of the storm's centre; the size is its strongest sustained wind. Hurricane strength starts at 74 mph (119 km/h)."),
        "ev_volcanoes" => ("Volcano", "A volcano that is erupting or showing signs of unrest, as reported by the Smithsonian Global Volcanism Program and others. Ash clouds can disrupt flights far downwind."),
        "ev_floods" => ("Flood", "Water covering normally dry land, from heavy rain, overflowing rivers, snowmelt or storm surge. Floods often cover a wide region; the outline on the map shows the area reported."),
        "ev_earthquakes" => ("Earthquake", "Sudden shaking as rocks slip along a fault. Magnitude measures the energy released; each whole number is about 32 times more energy. Damage also depends on depth and distance."),
        "ev_ice" => ("Sea and lake ice", "Notable icebergs and changes in sea or lake ice, mostly tracked by the US National Ice Center. Large Antarctic icebergs are named and followed for years; their size is the area in square miles or km²."),
        "ev_drought" => ("Drought", "A long period of unusually low rainfall that leaves soil, rivers and reservoirs short of water."),
        "ev_dust" => ("Dust and haze", "Dust storms, sand storms, and smoke or pollution haze large enough to be seen from space. They reduce visibility and air quality."),
        "ev_landslides" => ("Landslide", "Earth, rock or mud sliding down a slope, often set off by heavy rain or an earthquake."),
        "ev_snow" => ("Snow", "Snow events notable enough to be seen from space, such as major blizzards or unusual snow cover."),
        "ev_temp" => ("Temperature extremes", "Unusual heat waves or cold waves affecting a region."),
        "ev_water" => ("Water colour", "Changes in the colour of oceans or lakes seen by satellites, such as algae blooms or plumes of sediment."),
        "ev_manmade" => ("Man-made", "Human-caused events large enough to be seen from space, such as industrial fires, oil spills or explosions."),
        "ev_ended" => ("Ended", "The reporting agency has closed the event, for example a fire that is contained or a storm that has dissipated. Ended events stay in the list for 30 days."),
        "ev_size" => ("Event size", "For fires, the area burned. For storms, the strongest sustained wind near the centre (averaged over one minute). For earthquakes, the magnitude. For icebergs, the area."),
        "ev_dist" => ("Distance", "Straight-line distance from the place you are viewing to the closest reported point of the event, and the compass direction toward it."),
        "eonet" => ("NASA EONET", "The Earth Observatory Natural Event Tracker: a free NASA service that gathers natural events reported by agencies worldwide (fire services, the Joint Typhoon Warning Center, the Smithsonian volcano programme and others) into one feed. Locations are approximate, and an event can appear hours or days after it starts."),
        "us_source" => ("US forecast source", "Open-Meteo blends the US models with other national weather services, looks 16 days ahead and includes the UV index. The National Weather Service forecast is written by the local US forecast office and shows conditions measured at the nearest station; it covers about 7 days and has no UV index. Places outside the US always use Open-Meteo."),
        "radar_time" => ("Radar time", "Move the slider to see earlier radar pictures, or press Play to run through the last two hours. Pictures are 10 minutes apart; the right end is the newest one."),
        "yard_lights" => ("Yard lights", "They turn on by themselves an hour before sunset and off an hour after sunrise, and stay on all day from December 24 to 26. Use the switch to change them until the next time they would turn on or off."),
        "radar_opacity" => ("Radar opacity", "How solid the radar colours are drawn. Lower it to see city names, roads and borders through the rain and snow colours."),
        _ => return None,
    })
}

/// Glossary key for a WMO weather code.
pub fn wmo_key(code: Option<f64>) -> &'static str {
    match code.map(|c| c as i32).unwrap_or(-1) {
        0..=3 => "sky",
        45 | 48 => "fog",
        51 | 53 | 55 => "drizzle",
        56 | 57 | 66 | 67 => "freezing",
        61 | 63 | 65 => "rain",
        80..=82 => "showers",
        71 | 73 | 75 | 77 | 85 | 86 => "snow",
        95 | 96 | 99 => "thunder",
        _ => "conditions",
    }
}

/// Glossary key for a label shown in the UI.
pub fn key_for_label(label: &str) -> Option<&'static str> {
    Some(match label {
        "Wind" => "wind",
        "Gusts" => "gusts",
        "Humidity" => "humidity",
        "Dew point" => "dew",
        "Pressure" => "pressure",
        "Visibility" => "visibility",
        "Cloud cover" => "clouds",
        "UV index" | "UV" => "uv",
        "Rain today" => "rain_today",
        "Rain" => "pop",
        "Precip" => "precip",
        "Sunrise" | "Sunset" | "Sun" => "sun",
        "Daylight" => "daylight",
        "Moon" => "moon",
        "Feels" | "Feels like" => "feels",
        "Temp" => "temp",
        "Low" | "High" => "hilo",
        "Conditions" => "conditions",
        "PM2.5" => "pm25",
        "PM10" => "pm10",
        "Ozone (O₃)" => "o3",
        "NO₂" => "no2",
        "SO₂" => "so2",
        "CO" => "co",
        _ => return None,
    })
}

thread_local! {
    static ENABLED: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
    static ZONES: RefCell<Vec<(Rect, &'static str)>> = const { RefCell::new(Vec::new()) };
    static HOVER: RefCell<(Option<&'static str>, f64)> = const { RefCell::new((None, 0.0)) };
}

pub fn set_enabled(on: bool) {
    ENABLED.with(|e| e.set(on));
}

fn enabled() -> bool {
    ENABLED.with(|e| e.get())
}

/// Register a tooltip zone (screen coordinates).
pub fn zone(rect: Rect, key: &'static str) {
    if enabled() && lookup(key).is_some() {
        ZONES.with(|z| z.borrow_mut().push((rect, key)));
    }
}

/// Forget the zones of a frame that has no tooltips of its own (the native
/// look paints these parts off-screen).
pub fn clear() {
    ZONES.with(|z| z.borrow_mut().clear());
}

/// Register a zone clipped to the visible part of `ui` (for scroll areas).
pub fn zone_in(ui: &Ui, rect: Rect, key: &'static str) {
    let r = rect.intersect(ui.clip_rect());
    if r.is_positive() {
        zone(r, key);
    }
}

/// Register a zone for a text label and draw a subtle dotted underline under it.
pub fn term(p: &egui::Painter, rect: Rect, key: &'static str, col: Color32) {
    if !enabled() || lookup(key).is_none() {
        return;
    }
    let y = rect.bottom() - 0.5;
    let mut x = rect.left();
    let c = col.gamma_multiply(0.55);
    while x < rect.right() {
        p.line_segment(
            [Pos2::new(x, y), Pos2::new((x + 1.5).min(rect.right()), y)],
            Stroke::new(1.0_f32, c),
        );
        x += 3.0;
    }
    zone(rect, key);
}

/// Called once per frame after all views have painted.
pub fn show(ctx: &egui::Context, th: &Theme, enabled: bool, blocked: bool) {
    let zones = ZONES.with(|z| std::mem::take(&mut *z.borrow_mut()));
    if !enabled || blocked {
        HOVER.with(|h| *h.borrow_mut() = (None, 0.0));
        return;
    }
    let Some(pos) = ctx.input(|i| i.pointer.hover_pos()) else {
        return;
    };
    let now = ctx.input(|i| i.time);
    let hit = zones
        .iter()
        .rev()
        .find(|(r, _)| r.contains(pos))
        .map(|(_, k)| *k);
    let since = HOVER.with(|h| {
        let mut h = h.borrow_mut();
        if h.0 != hit {
            *h = (hit, now);
        }
        h.1
    });
    let Some(key) = hit else { return };
    let delay = 0.45;
    if now - since < delay {
        ctx.request_repaint_after(std::time::Duration::from_secs_f64(
            delay - (now - since) + 0.01,
        ));
        return;
    }
    let Some((title, body)) = lookup(key) else {
        return;
    };
    let p = ctx.layer_painter(LayerId::new(Order::Tooltip, Id::new("glossary-tip")));
    let w = 300.0;
    let (bg, border, tc, dc) = match th.style {
        Style::Broadcast => (hex(0x10265E), th.hot, Color32::WHITE, hex(0xD8E4FF)),
        Style::Aero => (hex(0xFFFFFF), hex(0x767676), Color32::BLACK, hex(0x3B3B3B)),
        _ => (hex(0xFFFFE1), Color32::BLACK, Color32::BLACK, hex(0x202020)),
    };
    let galley = p.layout(body.to_string(), draw::font(12.0, false), dc, w - 20.0);
    let h = galley.size().y + 38.0;
    let screen = ctx.screen_rect();
    let mut r = Rect::from_min_size(pos + Vec2::new(14.0, 20.0), Vec2::new(w, h));
    if r.right() > screen.right() - 4.0 {
        r = r.translate(Vec2::new(screen.right() - 4.0 - r.right(), 0.0));
    }
    if r.bottom() > screen.bottom() - 4.0 {
        r = r.translate(Vec2::new(0.0, pos.y - 10.0 - r.bottom()));
    }
    let (bg, border, rad) = match th.mac {
        // Classic Mac OS and Aqua tooltips: pale yellow; modern macOS: light grey.
        Some(crate::theme::Mac::Yosemite | crate::theme::Mac::BigSur) => {
            (hex(0xF6F6F6), hex(0xC8C8C8), 6.0)
        }
        Some(_) => (hex(0xFFFFC7), hex(0x8A8A8A), 0.0),
        None => (
            bg,
            border,
            if th.style == Style::Classic { 0.0 } else { 4.0 },
        ),
    };
    p.rect_filled(
        r.translate(Vec2::new(2.0, 3.0)),
        draw::cr(rad),
        rgba(0x000000, 60),
    );
    p.rect_filled(r, draw::cr(rad), bg);
    if th.style == Style::Aero && th.mac.is_none() {
        // Windows 7 tooltip: white fading to pale lavender-grey.
        draw::rgrad(&p, r, rad, &[(0.0, hex(0xFFFFFF)), (1.0, hex(0xE4E5F0))]);
    }
    p.rect_stroke(
        r,
        draw::cr(rad),
        Stroke::new(1.0_f32, border),
        egui::StrokeKind::Inside,
    );
    draw::info_icon(&p, r.min + Vec2::new(16.0, 16.0), 7.0);
    text(
        &p,
        r.min + Vec2::new(30.0, 9.0),
        Align2::LEFT_TOP,
        title,
        12.5,
        tc,
        true,
        None,
    );
    p.galley(r.min + Vec2::new(10.0, 30.0), galley, dc);
}

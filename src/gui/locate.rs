//! "My location": where this computer is, for the weather button and the map.
//!
//! The operating system's location service is asked first (Core Location on
//! macOS, Geolocator on Windows, the location portal on Linux), which also
//! means the system's own permission prompt and settings apply. If it cannot
//! tell, the position is estimated from the internet address. If the user has
//! refused, nothing else is tried.
//!
//! The exact position stays in memory on this computer: the weather services
//! and the place-name lookup get it rounded to 0.01 degrees (about 1 km).

use crate::app_core::Wake;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};
use weather::api::Client;
use weather::location::Location;

/// How long to wait for the system, including the time the user needs to
/// answer a permission prompt.
const PATIENCE: Duration = Duration::from_secs(60);

#[derive(Clone, Copy, Debug, PartialEq)]
struct Fix {
    lat: f64,
    lon: f64,
    accuracy_m: f64,
}

#[derive(Debug)]
enum Fail {
    /// The user or the system's settings do not allow it.
    Denied,
    /// No service, no signal, or no answer.
    Unavailable(String),
}

type Answer = Result<Fix, Fail>;

/// The computer's position and the place it is in.
#[derive(Clone, Debug)]
pub struct Position {
    /// Named place with rounded coordinates, for forecasts.
    pub place: Location,
    pub lat: f64,
    pub lon: f64,
    pub accuracy_m: f64,
    /// Estimated from the internet address.
    pub estimate: bool,
    pub at: Instant,
}

/// Ask for the position. Call on the main thread: macOS and Windows show
/// their permission prompt from there.
pub fn find(client: &Client, wake: Wake) -> Receiver<Result<Position, String>> {
    let (tx, rx) = channel();
    let (ftx, frx) = channel();
    // For tests and screenshots: "lat,lon" or "denied".
    match std::env::var("WEATHER_FAKE_POSITION") {
        Ok(v) => {
            let _ = ftx.send(match weather::location::parse_coords(&v) {
                Some((lat, lon)) => Ok(Fix {
                    lat,
                    lon,
                    accuracy_m: 40.0,
                }),
                None if v == "denied" => Err(Fail::Denied),
                None => Err(Fail::Unavailable("test".into())),
            });
        }
        Err(_) => platform::request(ftx),
    }
    let client = client.clone();
    std::thread::spawn(move || {
        let answer = frx
            .recv_timeout(PATIENCE)
            .unwrap_or_else(|_| Err(Fail::Unavailable("no answer".into())));
        let _ = tx.send(resolve(&client, answer));
        wake();
    });
    rx
}

fn resolve(client: &Client, answer: Answer) -> Result<Position, String> {
    if std::env::var_os("WEATHER_DEBUG").is_some() {
        match &answer {
            Ok(f) => eprintln!("location: {f:?}"),
            Err(Fail::Denied) => eprintln!("location: refused"),
            Err(Fail::Unavailable(why)) => eprintln!("location: unavailable: {why}"),
        }
    }
    match answer {
        Ok(f) => Ok(Position {
            place: weather::location::place_at(client, f.lat, f.lon),
            lat: f.lat,
            lon: f.lon,
            accuracy_m: f.accuracy_m,
            estimate: false,
            at: Instant::now(),
        }),
        Err(Fail::Denied) => Err(platform::DENIED.into()),
        Err(Fail::Unavailable(_)) => {
            let e = client.locate_by_address().map_err(|_| {
                "Your location could not be found. Search for a city or ZIP code instead."
                    .to_string()
            })?;
            Ok(Position {
                lat: e.place.lat,
                lon: e.place.lon,
                accuracy_m: e.accuracy_km * 1000.0,
                place: e.place,
                estimate: true,
                at: Instant::now(),
            })
        }
    }
}

// ------------------------------------------------------------------- macOS

#[cfg(target_os = "macos")]
mod platform {
    use super::*;
    use objc2::rc::Retained;
    use objc2::runtime::{NSObject, ProtocolObject};
    use objc2::{define_class, msg_send, DefinedClass, MainThreadMarker, MainThreadOnly};
    use objc2_core_location::{
        kCLLocationAccuracyHundredMeters, CLAuthorizationStatus, CLLocation, CLLocationManager,
        CLLocationManagerDelegate,
    };
    use objc2_foundation::{NSArray, NSError, NSObjectProtocol};
    use std::cell::RefCell;

    pub const DENIED: &str = "Weather is not allowed to use your location. Turn it on in System \
         Settings > Privacy & Security > Location Services.";

    thread_local! {
        /// Kept until the next request; the manager only holds its delegate weakly.
        static ACTIVE: RefCell<Option<(Retained<CLLocationManager>, Retained<Finder>)>> =
            const { RefCell::new(None) };
    }

    define_class!(
        #[unsafe(super(NSObject))]
        #[thread_kind = MainThreadOnly]
        #[name = "WeatherLocationFinder"]
        #[ivars = Sender<Answer>]
        struct Finder;

        unsafe impl NSObjectProtocol for Finder {}

        unsafe impl CLLocationManagerDelegate for Finder {
            // Also called once as soon as the delegate is set.
            #[unsafe(method(locationManagerDidChangeAuthorization:))]
            fn authorization_changed(&self, m: &CLLocationManager) {
                match unsafe { m.authorizationStatus() } {
                    CLAuthorizationStatus::NotDetermined => unsafe {
                        m.requestWhenInUseAuthorization()
                    },
                    CLAuthorizationStatus::Denied | CLAuthorizationStatus::Restricted => {
                        let _ = self.ivars().send(Err(Fail::Denied));
                    }
                    _ => unsafe { m.requestLocation() },
                }
            }

            #[unsafe(method(locationManager:didUpdateLocations:))]
            fn updated(&self, _m: &CLLocationManager, all: &NSArray<CLLocation>) {
                if let Some(l) = all.lastObject() {
                    let c = unsafe { l.coordinate() };
                    let _ = self.ivars().send(Ok(Fix {
                        lat: c.latitude,
                        lon: c.longitude,
                        accuracy_m: unsafe { l.horizontalAccuracy() }.max(0.0),
                    }));
                }
            }

            #[unsafe(method(locationManager:didFailWithError:))]
            fn failed(&self, _m: &CLLocationManager, e: &NSError) {
                const DENIED: isize = 1; // kCLErrorDenied
                let _ = self.ivars().send(Err(if e.code() == DENIED {
                    Fail::Denied
                } else {
                    Fail::Unavailable(e.localizedDescription().to_string())
                }));
            }
        }
    );

    pub fn request(tx: Sender<Answer>) {
        let Some(mtm) = MainThreadMarker::new() else {
            let _ = tx.send(Err(Fail::Unavailable("not on the main thread".into())));
            return;
        };
        let finder = Finder::alloc(mtm).set_ivars(tx);
        let finder: Retained<Finder> = unsafe { msg_send![super(finder), init] };
        unsafe {
            let m = CLLocationManager::new();
            m.setDesiredAccuracy(kCLLocationAccuracyHundredMeters);
            ACTIVE.with(|a| *a.borrow_mut() = Some((m.clone(), finder.clone())));
            m.setDelegate(Some(ProtocolObject::from_ref(&*finder)));
        }
    }
}

// ----------------------------------------------------------------- Windows

#[cfg(windows)]
mod platform {
    use super::*;
    use windows::core::Result as WinResult;
    use windows::Devices::Geolocation::{GeolocationAccessStatus, Geolocator};
    use windows::Foundation::{IAsyncOperation, TimeSpan};

    pub const DENIED: &str = "Weather is not allowed to use your location. Turn on location \
         services for desktop apps in Windows Settings > Privacy & security > Location.";

    const SECOND: i64 = 10_000_000; // TimeSpan counts 100 ns steps
    const E_ACCESSDENIED: i32 = 0x8007_0005_u32 as i32;

    pub fn request(tx: Sender<Answer>) {
        // Windows shows its prompt only when asked from the window's thread.
        let access = Geolocator::RequestAccessAsync();
        std::thread::spawn(move || {
            let _ = tx.send(position(access));
        });
    }

    fn position(access: WinResult<IAsyncOperation<GeolocationAccessStatus>>) -> Answer {
        let fix = || -> WinResult<Option<Fix>> {
            if access?.get()? == GeolocationAccessStatus::Denied {
                return Ok(None);
            }
            // A position up to five minutes old will do; wait 20 s for a new one.
            let c = Geolocator::new()?
                .GetGeopositionAsyncWithAgeAndTimeout(
                    TimeSpan {
                        Duration: 300 * SECOND,
                    },
                    TimeSpan {
                        Duration: 20 * SECOND,
                    },
                )?
                .get()?
                .Coordinate()?;
            let p = c.Point()?.Position()?;
            Ok(Some(Fix {
                lat: p.Latitude,
                lon: p.Longitude,
                accuracy_m: c.Accuracy()?,
            }))
        };
        match fix() {
            Ok(Some(f)) => Ok(f),
            Ok(None) => Err(Fail::Denied),
            Err(e) if e.code().0 == E_ACCESSDENIED => Err(Fail::Denied),
            Err(e) => Err(Fail::Unavailable(e.to_string())),
        }
    }
}

// ------------------------------------------------------------------- Linux

#[cfg(not(any(windows, target_os = "macos")))]
mod platform {
    use super::*;
    use ashpd::desktop::location::{Accuracy, LocationProxy};
    use ashpd::desktop::ResponseError;
    use futures_lite::{future, StreamExt};

    pub const DENIED: &str = "Weather is not allowed to use your location. Turn on location \
         services in your system's privacy settings.";

    /// Wait for the portal, which asks GeoClue. Desktops without a working
    /// location service often do not answer at all.
    const WAIT: Duration = Duration::from_secs(20);

    pub fn request(tx: Sender<Answer>) {
        let late = tx.clone();
        std::thread::spawn(move || {
            std::thread::sleep(WAIT);
            let _ = late.send(Err(Fail::Unavailable("the portal did not answer".into())));
        });
        std::thread::spawn(move || {
            let _ = tx.send(match future::block_on(portal()) {
                Ok(f) => Ok(f),
                Err(ashpd::Error::Response(ResponseError::Cancelled)) => Err(Fail::Denied),
                Err(e) => Err(Fail::Unavailable(e.to_string())),
            });
        });
    }

    async fn portal() -> ashpd::Result<Fix> {
        let proxy = LocationProxy::new().await?;
        let session = proxy
            .create_session(None, None, Some(Accuracy::Exact))
            .await?;
        let mut updates = proxy.receive_location_updated().await?;
        proxy.start(&session, None).await?.response()?;
        let l = updates.next().await.ok_or(ashpd::Error::NoResponse)?;
        let _ = session.close().await;
        Ok(Fix {
            lat: l.latitude(),
            lon: l.longitude(),
            accuracy_m: l.accuracy().max(0.0),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Prints what this machine's location service answers. Not a check: run
    /// it by hand with `cargo test --bin weather-gui locate -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn ask_this_machine() {
        let (tx, rx) = channel();
        platform::request(tx);
        println!("answer: {:?}", rx.recv_timeout(Duration::from_secs(30)));
    }
}

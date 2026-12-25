# Retro Weather for ArcaOS and OS/2

A separate version in C, because Rust has no compiler for OS/2. It shares the data services and the
look of the main app, not its code.

- `weatherpm.exe`: the app, for Presentation Manager (~580 KB)
- `weather.exe`: the forecast in a text window (~290 KB)

Both are single 32-bit programs with no libraries to install. HTTPS is built in (Mbed TLS), so
ArcaOS's own curl and OpenSSL packages are not needed.

**Status: first test version. It has not been run on ArcaOS yet**, see [Testing](#testing).

![OS/2 Warp style](../screenshots/arcaos-warp.png)
![Local Forecast 2000s](../screenshots/arcaos-cast.png)

## What it does

Place search, current conditions, hourly (72 hours) and 10-day forecasts, air quality index, US
weather alerts, up to 24 saved places, a unit choice for each measurement, 12 or 24-hour clock,
automatic refresh, and two themes: OS/2 Warp style and Local Forecast 2000s.

Not here (yet): radar map, natural events, holiday scenes, sounds, notifications, the National
Weather Service as forecast source, "My location", and automatic updates.

How to use it is in [readme.txt](readme.txt), which is also in the download.

## Build

On Linux (x86-64), with curl, patch and zip:

```bash
sh os2/build.sh
```

This downloads Open Watcom 2 and the Mbed TLS source on the first run, and leaves the programs and
`Weather-ArcaOS-<version>.zip` in `os2/build`.

## Testing

```bash
sh os2/tests/run.sh
```

This builds the same code for Linux with memory and undefined-behavior checks, then runs the unit
tests, whole forecasts over HTTPS against a stand-in for the weather services (`tests/fake.py`),
server failures, an untrusted certificate, and random clicks and keys.

`src/pm.c` is the only part that needs Presentation Manager, and is kept small for that reason: the
app draws into memory (`canvas.c`, `theme.c`, `icons.c`, `ui.c`), and `pm.c` copies the picture to
the window and passes on input.

The OS/2 programs themselves have been run under [2ine](https://github.com/icculus/2ine): the text
version including real HTTPS connections, the window version with a stand-in for the window system.

## Files

| File | What it has |
|---|---|
| `src/pm.c`, `src/weatherpm.rc` | window, menu, keyboard and mouse |
| `src/ui.c` | the pages and what clicks and keys do |
| `src/canvas.c`, `src/theme.c`, `src/icons.c` | drawing |
| `src/data.c`, `src/json.c` | places, units, settings, reading the replies |
| `src/net.c` | HTTPS |
| `src/cli.c` | the text version |
| `src/fonts.c`, `src/roots.c` | written by `tools/fonts.py` and `tools/roots.py` |
| `tls/` | which parts of Mbed TLS are used |

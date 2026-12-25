"""A stand-in for the weather services, so the programs can be tested through
the whole HTTPS path without the internet. It is an HTTPS proxy that answers
for every host itself.

    python3 tests/fake.py <folder for certificates> <port> [scene]

Then run the program with HTTPS_PROXY=http://127.0.0.1:<port> and
WEATHER_CA_FILE=<folder>/ca.pem. Scenes: storm (default), snow, calm, broken,
limit, empty."""
import json
import math
import os
import socket
import ssl
import subprocess
import sys
import threading
from datetime import datetime, timedelta
from urllib.parse import parse_qs, urlparse

folder, port = sys.argv[1], int(sys.argv[2])
scene = sys.argv[3] if len(sys.argv) > 3 else "storm"
NOW = datetime(2026, 12, 25, 14, 15)
HOSTS = ["api.open-meteo.com", "geocoding-api.open-meteo.com",
         "air-quality-api.open-meteo.com", "api.weather.gov"]


def certificates():
    os.makedirs(folder, exist_ok=True)
    if os.path.exists(folder + "/host.pem"):
        return

    def run(*a):
        subprocess.run(["openssl", *a], check=True, capture_output=True, cwd=folder)
    run("req", "-x509", "-newkey", "rsa:2048", "-nodes", "-keyout", "ca.key", "-out", "ca.pem",
        "-days", "30", "-subj", "/CN=Test CA")
    run("req", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:prime256v1", "-nodes", "-keyout",
        "host.key", "-out", "host.csr", "-subj", "/CN=weather test")
    with open(folder + "/ext", "w") as f:
        f.write("subjectAltName=" + ",".join("DNS:" + h for h in HOSTS))
    run("x509", "-req", "-in", "host.csr", "-CA", "ca.pem", "-CAkey", "ca.key", "-CAcreateserial",
        "-days", "30", "-extfile", "ext", "-out", "host.pem")


CODES = {"storm": [2, 3, 61, 63, 95, 80, 1, 0, 2, 45], "snow": [73, 75, 71, 3, 2, 1, 0, 71, 73, 77]}


def forecast(q):
    lat = float(q["latitude"][0])
    base = {"snow": -4.0, "calm": 21.0}.get(scene, 14.0)
    codes = CODES.get(scene, [0, 1, 0, 2, 1, 0, 0, 1, 3, 0])
    hours = [NOW.replace(hour=0, minute=0) + timedelta(hours=i) for i in range(240)]
    temp = [round(base + 5 * math.sin((h.hour - 9) / 24 * 2 * math.pi) + 2 * math.sin(i / 40), 1)
            for i, h in enumerate(hours)]
    code = [codes[(i // 24 + (1 if i % 24 > 15 else 0)) % 10] for i in range(240)]
    wet = [c > 50 for c in code]
    day = [7 <= h.hour < 17 for h in hours]
    snowy = [c in (71, 73, 75, 77) for c in code]
    days = [NOW + timedelta(days=i) for i in range(10)]
    n = hours.index(NOW.replace(minute=0))
    return {
        "latitude": lat, "utc_offset_seconds": -25200, "timezone": "America/Denver",
        "current": {
            "time": NOW.strftime("%Y-%m-%dT%H:%M"), "temperature_2m": temp[n],
            "relative_humidity_2m": 62, "apparent_temperature": round(temp[n] - 3.2, 1),
            "dew_point_2m": round(temp[n] - 7, 1), "is_day": 1,
            "precipitation": 1.2 if wet[n] else 0.0, "snowfall": 0.7 if snowy[n] else 0.0,
            "weather_code": code[n], "cloud_cover": 65, "pressure_msl": 1009.4,
            "wind_speed_10m": 22.5, "wind_direction_10m": 285, "wind_gusts_10m": 41.8,
            "visibility": 14500.0, "uv_index": 1.4},
        "hourly": {
            "time": [h.strftime("%Y-%m-%dT%H:%M") for h in hours], "temperature_2m": temp,
            "apparent_temperature": [round(t - 3, 1) for t in temp],
            "relative_humidity_2m": [50 + i % 40 for i in range(240)],
            "precipitation_probability": [(55 + i % 40) if w else i % 20
                                          for i, w in enumerate(wet)],
            "precipitation": [0.8 if w else 0 for w in wet],
            "snowfall": [0.5 if s else 0 for s in snowy], "weather_code": code,
            "wind_speed_10m": [round(12 + 9 * math.sin(i / 9), 1) for i in range(240)],
            "wind_direction_10m": [(i * 7) % 360 for i in range(240)],
            "wind_gusts_10m": [round(24 + 9 * math.sin(i / 9), 1) for i in range(240)],
            "uv_index": [1.5 if d else 0 for d in day], "is_day": [int(d) for d in day]},
        "daily": {
            "time": [d.strftime("%Y-%m-%d") for d in days], "weather_code": codes,
            "temperature_2m_max": [max(temp[i * 24:i * 24 + 24]) for i in range(10)],
            "temperature_2m_min": [min(temp[i * 24:i * 24 + 24]) for i in range(10)],
            "sunrise": [d.strftime("%Y-%m-%dT07:18") for d in days],
            "sunset": [d.strftime("%Y-%m-%dT16:41") for d in days],
            "daylight_duration": [33780.0] * 10, "uv_index_max": [1.8] * 10,
            "precipitation_sum": [6.4 if c > 50 else 0 for c in codes],
            "snowfall_sum": [4.2 if c in (71, 73, 75, 77) else 0 for c in codes],
            "precipitation_probability_max": [85 if c > 50 else 10 for c in codes],
            "wind_speed_10m_max": [24.0 + i for i in range(10)],
            "wind_gusts_10m_max": [44.0 + i for i in range(10)],
            "wind_direction_10m_dominant": [(285 + i * 20) % 360 for i in range(10)]}}


PLACES = [("Denver", "Colorado", "United States", "US", 39.7392, -104.9847),
          ("Denver", "North Carolina", "United States", "US", 35.5315, -81.0298),
          ("Paris", "\u00cele-de-France", "France", "FR", 48.8534, 2.3488),
          ("Paris", "Texas", "United States", "US", 33.6609, -95.5555),
          ("Z\u00fcrich", "Zurich", "Switzerland", "CH", 47.3667, 8.55),
          ("Gda\u0144sk", "Pomerania", "Poland", "PL", 54.3523, 18.6491)]


def search(q):
    name = q["name"][0].lower().replace("\u00fc", "u")
    hit = [p for p in PLACES if p[0].lower().replace("\u00fc", "u").startswith(name)]
    if not hit:
        return {"generationtime_ms": 0.2}
    return {"results": [dict(zip(("name", "admin1", "country", "country_code", "latitude",
                                  "longitude"), p)) for p in hit]}


ALERT = """...WINTER STORM WARNING IN EFFECT UNTIL 6 PM MST SATURDAY...

* WHAT...Heavy snow expected. Total snow accumulations between 6 and
12 inches. Winds gusting as high as 45 mph.

* WHERE...The Denver metro area and the Palmer Divide.

* WHEN...From 6 PM this evening to 6 PM MST Saturday.

* IMPACTS...Travel could be very difficult. The hazardous conditions
could impact the evening commute."""


def alerts():
    if scene == "calm":
        return {"features": []}

    def one(event, severity, text):
        return {"properties": {
            "event": event, "severity": severity, "areaDesc": "Denver County; Douglas County",
            "senderName": "NWS Denver CO", "ends": "2026-12-26T18:00:00-07:00",
            "expires": "2026-12-25T22:00:00-07:00",
            "headline": event + " issued December 25 at 1:02PM MST by NWS Denver CO",
            "description": text, "instruction": "If you must travel, keep an extra flashlight,\n"
            "food, and water in your vehicle in case of an emergency."}}
    return {"features": [one("Winter Storm Warning", "Severe", ALERT),
                         one("Wind Advisory", "Moderate", "* WHAT...West winds 25 to 35 mph with "
                             "gusts\nup to 55 mph expected.\n\n" * 12)]}


def answer(host, path):
    u = urlparse(path)
    q = parse_qs(u.query)
    if scene == "limit":
        return 429, json.dumps({"error": True, "reason": "Daily API request limit exceeded."})
    if scene == "broken":
        return 200, '{"current":{"time":"2026-'
    if host.startswith("geocoding"):
        return 200, json.dumps(search(q))
    if host.startswith("air"):
        return 200, json.dumps({"current": {"us_aqi": 42, "european_aqi": 31}})
    if host.startswith("api.weather"):
        return 200, json.dumps(alerts())
    return 200, json.dumps(forecast(q))


def head(s):
    data = b""
    while b"\r\n\r\n" not in data:
        more = s.recv(4096)
        if not more:
            return None
        data += more
    return data.decode("latin1")


def serve(s, context):
    try:
        ask = head(s)
        if not ask or not ask.startswith("CONNECT "):
            return s.close()
        host = ask.split()[1].split(":")[0]
        s.sendall(b"HTTP/1.1 200 OK\r\n\r\n")
        t = context.wrap_socket(s, server_side=True)
        ask = head(t)
        path = ask.split()[1]
        print(host, path[:70], flush=True)
        code, body = answer(host, path)
        body = body.encode()
        if scene == "empty":
            t.close()
            return
        t.sendall(b"HTTP/1.1 %d X\r\nContent-Type: application/json\r\n" % code)
        if host.startswith("api.open"):
            # In pieces, the way the real service sends long replies.
            t.sendall(b"Transfer-Encoding: chunked\r\n\r\n")
            for i in range(0, len(body), 5000):
                part = body[i:i + 5000]
                t.sendall(b"%x\r\n" % len(part) + part + b"\r\n")
            t.sendall(b"0\r\n\r\n")
        else:
            t.sendall(b"Content-Length: %d\r\n\r\n" % len(body) + body)
        t.close()
    except (OSError, ssl.SSLError) as e:
        print("connection:", e, flush=True)


certificates()
ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
ctx.load_cert_chain(folder + "/host.pem", folder + "/host.key")
listener = socket.create_server(("127.0.0.1", port))
print("ready", flush=True)
while True:
    c, _ = listener.accept()
    threading.Thread(target=serve, args=(c, ctx), daemon=True).start()

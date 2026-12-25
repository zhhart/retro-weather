#include <ctype.h>
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "data.h"
#include "json.h"
#include "net.h"

static void copy(char *out, size_t size, const char *in)
{
    size_t n = in ? strlen(in) : 0;
    if (n >= size) {
        n = size - 1;
        /* Not in the middle of a UTF-8 letter. */
        while (n > 0 && ((unsigned char)in[n] & 0xC0) == 0x80)
            n--;
    }
    if (n)
        memcpy(out, in, n);
    out[n] = 0;
}

/* ------------------------------------------------------------------ units */

const UnitKind unit_kinds[UNIT_KINDS] = {
    { "temp", "Temperature", 2, { "f", "c" }, { "\xC2\xB0" "F", "\xC2\xB0" "C" } },
    { "wind", "Wind speed", 4, { "mph", "kmh", "ms", "kn" }, { "mph", "km/h", "m/s", "knots" } },
    { "pressure", "Air pressure", 3, { "inhg", "hpa", "mmhg" }, { "inHg", "hPa", "mmHg" } },
    { "rain", "Rain and snow", 2, { "in", "mm" }, { "inches", "mm / cm" } },
    { "distance", "Distance", 2, { "mi", "km" }, { "miles", "km" } },
};

void units_preset(Units *u, int imperial)
{
    int i;
    for (i = 0; i < UNIT_KINDS; i++)
        u->pick[i] = imperial ? 0 : 1;
}

int uses_imperial(const char *cc)
{
    return strcmp(cc, "US") == 0 || strcmp(cc, "LR") == 0 || strcmp(cc, "MM") == 0 ||
           strcmp(cc, "PR") == 0;
}

/* Rounds halves away from zero, and never gives "-0". */
static long whole(double v)
{
    return (long)(v < 0 ? v - 0.5 : v + 0.5);
}

static char *none(char *out)
{
    strcpy(out, "--");
    return out;
}

double temp_in(const Units *u, double c)
{
    return u->pick[U_TEMP] == 0 ? c * 1.8 + 32 : c;
}

char *temp_text(char *out, const Units *u, double c)
{
    if (!HAS(c))
        return none(out);
    sprintf(out, "%ld\xC2\xB0", whole(temp_in(u, c)));
    return out;
}

char *wind_text(char *out, const Units *u, double kmh)
{
    static const double per[4] = { 1.609344, 1.0, 3.6, 1.852 };
    static const char *const label[4] = { "mph", "km/h", "m/s", "kn" };
    int k = u->pick[U_WIND];
    double v;
    if (!HAS(kmh))
        return none(out);
    v = kmh / per[k];
    /* 1 m/s is over 2 mph: whole numbers would be too coarse. */
    if (k == 2 && v < 9.95)
        sprintf(out, "%.1f m/s", v);
    else
        sprintf(out, "%ld %s", whole(v), label[k]);
    return out;
}

char *pressure_text(char *out, const Units *u, double hpa)
{
    if (!HAS(hpa))
        return none(out);
    if (u->pick[U_PRESSURE] == 0)
        sprintf(out, "%.2f inHg", hpa * 0.02953);
    else if (u->pick[U_PRESSURE] == 1)
        sprintf(out, "%ld hPa", whole(hpa));
    else
        sprintf(out, "%ld mmHg", whole(hpa * 0.750062));
    return out;
}

char *rain_text(char *out, const Units *u, double mm)
{
    if (!HAS(mm))
        return none(out);
    if (u->pick[U_RAIN] == 0)
        sprintf(out, "%.2f in", mm / 25.4);
    else
        sprintf(out, "%.1f mm", mm);
    return out;
}

char *snow_text(char *out, const Units *u, double cm)
{
    if (!HAS(cm))
        return none(out);
    if (u->pick[U_RAIN] == 0)
        sprintf(out, "%.1f in", cm / 2.54);
    else
        sprintf(out, "%.1f cm", cm);
    return out;
}

char *distance_text(char *out, const Units *u, double metres)
{
    if (!HAS(metres))
        return none(out);
    if (u->pick[U_DISTANCE] == 0)
        sprintf(out, "%.1f mi", metres / 1609.344);
    else
        sprintf(out, "%.1f km", metres / 1000);
    return out;
}

char *percent_text(char *out, double v)
{
    if (!HAS(v))
        return none(out);
    sprintf(out, "%ld%%", whole(v));
    return out;
}

/* ------------------------------------------------------------------ words */

const char *sky_text(int code)
{
    switch (code) {
    case 0: return "Clear sky";
    case 1: return "Mainly clear";
    case 2: return "Partly cloudy";
    case 3: return "Overcast";
    case 45: return "Fog";
    case 48: return "Freezing fog";
    case 51: return "Light drizzle";
    case 53: return "Drizzle";
    case 55: return "Heavy drizzle";
    case 56: return "Light freezing drizzle";
    case 57: return "Freezing drizzle";
    case 61: return "Light rain";
    case 63: return "Rain";
    case 65: return "Heavy rain";
    case 66: return "Light freezing rain";
    case 67: return "Freezing rain";
    case 71: return "Light snow";
    case 73: return "Snow";
    case 75: return "Heavy snow";
    case 77: return "Snow grains";
    case 80: return "Light showers";
    case 81: return "Showers";
    case 82: return "Violent showers";
    case 85: return "Light snow showers";
    case 86: return "Snow showers";
    case 95: return "Thunderstorm";
    case 96: return "Thunderstorm, light hail";
    case 99: return "Thunderstorm, heavy hail";
    }
    return "Unknown";
}

const char *compass(double degrees)
{
    static const char *const names[16] = { "N", "NNE", "NE", "ENE", "E", "ESE", "SE", "SSE",
                                           "S", "SSW", "SW", "WSW", "W", "WNW", "NW", "NNW" };
    double d = fmod(degrees, 360);
    if (!HAS(degrees))
        return "";
    if (d < 0)
        d += 360;
    return names[(int)(d / 22.5 + 0.5) % 16];
}

const char *uv_word(double uv)
{
    return uv < 3 ? "Low" : uv < 6 ? "Moderate" : uv < 8 ? "High" : uv < 11 ? "Very high" : "Extreme";
}

const char *aqi_word(double a, int us)
{
    if (us)
        return a <= 50 ? "Good" : a <= 100 ? "Moderate" : a <= 150 ? "Sensitive groups"
             : a <= 200 ? "Unhealthy" : a <= 300 ? "Very unhealthy" : "Hazardous";
    return a <= 20 ? "Good" : a <= 40 ? "Fair" : a <= 60 ? "Moderate" : a <= 80 ? "Poor"
         : a <= 100 ? "Very poor" : "Extremely poor";
}

const char *moon_word(double unix_time, double *lit, int *waxing)
{
    static const char *const names[8] = { "New moon", "Waxing crescent", "First quarter",
                                          "Waxing gibbous", "Full moon", "Waning gibbous",
                                          "Last quarter", "Waning crescent" };
    const double month = 29.530588853;
    double age = fmod((unix_time - 947182440.0) / 86400, month);    /* new on 2000-01-06 */
    if (age < 0)
        age += month;
    *lit = (1 - cos(2 * 3.14159265358979 * age / month)) / 2;
    *waxing = age < month / 2;
    return names[(int)(age / month * 8 + 0.5) % 8];
}

const char *const weekday_names[7] = { "Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat" };
const char *const month_names[12] = { "Jan", "Feb", "Mar", "Apr", "May", "Jun",
                                      "Jul", "Aug", "Sep", "Oct", "Nov", "Dec" };

static int digits(const char *s, int n, short *out)
{
    int i, v = 0;
    for (i = 0; i < n; i++) {
        if (!isdigit((unsigned char)s[i]))
            return 0;
        v = v * 10 + (s[i] - '0');
    }
    *out = (short)v;
    return 1;
}

/* "2026-12-25" or "2026-12-25T14:05", and what follows is ignored. */
int parse_when(const char *s, When *w)
{
    memset(w, 0, sizeof *w);
    if (s == 0 || !digits(s, 4, &w->year) || s[4] != '-' || !digits(s + 5, 2, &w->month) ||
        s[7] != '-' || !digits(s + 8, 2, &w->day) || w->month < 1 || w->month > 12) {
        memset(w, 0, sizeof *w);
        return 0;
    }
    if (s[10] == 'T' && (!digits(s + 11, 2, &w->hour) || s[13] != ':' ||
                         !digits(s + 14, 2, &w->minute)))
        w->hour = w->minute = 0;
    return 1;
}

int weekday(const When *w)
{
    static const int shift[12] = { 0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4 };
    int y = w->year;
    if (w->month < 1)
        return 0;
    if (w->month < 3)
        y--;
    return (y + y / 4 - y / 100 + y / 400 + shift[w->month - 1] + w->day) % 7;
}

char *clock_text(char *out, const When *w, int h24)
{
    if (w->year == 0)
        return none(out);
    if (h24)
        sprintf(out, "%02d:%02d", w->hour, w->minute);
    else
        sprintf(out, "%d:%02d%s", w->hour % 12 ? w->hour % 12 : 12, w->minute,
                w->hour < 12 ? "am" : "pm");
    return out;
}

char *hour_text(char *out, const When *w, int h24)
{
    if (h24)
        sprintf(out, "%02d:00", w->hour);
    else
        sprintf(out, "%d%s", w->hour % 12 ? w->hour % 12 : 12, w->hour < 12 ? "am" : "pm");
    return out;
}

char *duration_text(char *out, double seconds)
{
    long m;
    if (!HAS(seconds))
        return none(out);
    m = whole(seconds / 60);
    sprintf(out, "%ldh %02ldm", m / 60, m % 60);
    return out;
}

char *place_text(char *out, int len, const Place *p)
{
    const char *second = p->region[0] && strcmp(p->region, p->name) != 0 ? p->region : "";
    /* The country only helps when it is not the obvious one. */
    const char *third = strcmp(p->code, "US") == 0 && *second ? "" : p->country;
    char line[200];
    sprintf(line, "%s%s%s%s%s", p->name, *second ? ", " : "", second, *third ? ", " : "", third);
    copy(out, len, line);
    return out;
}

/* --------------------------------------------------------------- settings */

void settings_default(Settings *s)
{
    memset(s, 0, sizeof *s);
    units_preset(&s->units, 1);
    s->refresh = 15;
    s->width = 960;
    s->height = 640;
    s->current = -1;
}

int same_place(const Place *a, const Place *b)
{
    return fabs(a->lat - b->lat) < 0.01 && fabs(a->lon - b->lon) < 0.01;
}

static void follow_country(Settings *s)
{
    if (!s->units_chosen && s->places > 0)
        units_preset(&s->units, uses_imperial(s->place[0].code));
}

int settings_choose(Settings *s, const Place *p)
{
    int i;
    for (i = 0; i < s->places; i++)
        if (same_place(&s->place[i], p)) {
            s->current = i;
            return 1;
        }
    if (s->places == MAX_PLACES)
        return 0;
    s->place[s->places] = *p;
    s->current = s->places++;
    follow_country(s);
    return 1;
}

void settings_remove(Settings *s, int index)
{
    if (index < 0 || index >= s->places)
        return;
    memmove(&s->place[index], &s->place[index + 1], (s->places - index - 1) * sizeof(Place));
    s->places--;
    if (s->current > index || s->current >= s->places)
        s->current--;
    if (s->current < 0 && s->places > 0)
        s->current = 0;
    follow_country(s);
}

/* Takes the text up to the next bar, and moves past it. */
static char *field(char **p)
{
    char *start = *p, *bar = strchr(start, '|');
    if (bar) {
        *bar = 0;
        *p = bar + 1;
    } else {
        *p = start + strlen(start);
    }
    return start;
}

static int limit(int v, int lo, int hi)
{
    return v < lo ? lo : v > hi ? hi : v;
}

int settings_load(Settings *s, const char *file)
{
    char line[512];
    FILE *f = fopen(file, "r");
    settings_default(s);
    if (f == 0)
        return 0;
    while (fgets(line, sizeof line, f)) {
        char *v = strchr(line, '='), *end;
        int k, i;
        if (line[0] == '#' || v == 0)
            continue;
        *v++ = 0;
        end = v + strlen(v);
        while (end > v && (end[-1] == '\n' || end[-1] == '\r'))
            *--end = 0;
        if (strcmp(line, "theme") == 0)
            s->theme = limit(atoi(v), 0, 99);
        else if (strcmp(line, "clock") == 0)
            s->h24 = atoi(v) == 24;
        else if (strcmp(line, "refresh") == 0)
            s->refresh = limit(atoi(v), 0, 1440);
        else if (strcmp(line, "start") == 0)
            s->start = limit(atoi(v), START_LAST, START_PLACES);
        else if (strcmp(line, "width") == 0)
            s->width = limit(atoi(v), 640, 8000);
        else if (strcmp(line, "height") == 0)
            s->height = limit(atoi(v), 440, 8000);
        else if (strcmp(line, "current") == 0)
            s->current = atoi(v);
        else if (strcmp(line, "place") == 0 && s->places < MAX_PLACES) {
            Place *p = &s->place[s->places];
            char *lat, *lon;
            copy(p->name, sizeof p->name, field(&v));
            copy(p->region, sizeof p->region, field(&v));
            copy(p->country, sizeof p->country, field(&v));
            copy(p->code, sizeof p->code, field(&v));
            lat = field(&v);
            lon = field(&v);
            p->lat = atof(lat);
            p->lon = atof(lon);
            if (p->name[0] && *lat && *lon && fabs(p->lat) <= 90 && fabs(p->lon) <= 180)
                s->places++;
        } else if (strncmp(line, "unit.", 5) == 0) {
            for (k = 0; k < UNIT_KINDS; k++)
                for (i = 0; i < unit_kinds[k].count; i++)
                    if (strcmp(line + 5, unit_kinds[k].key) == 0 &&
                        strcmp(v, unit_kinds[k].id[i]) == 0) {
                        s->units.pick[k] = i;
                        s->units_chosen = 1;
                    }
        }
    }
    fclose(f);
    if (s->current >= s->places || s->current < 0)
        s->current = s->places ? 0 : -1;
    if (s->start == START_FIRST && s->places)
        s->current = 0;
    follow_country(s);
    return 1;
}

int settings_save(const Settings *s, const char *file)
{
    int i, bad;
    FILE *f = fopen(file, "w");
    if (f == 0)
        return 0;
    fprintf(f, "# Settings of Retro Weather. Place names are UTF-8.\n");
    fprintf(f, "theme=%d\nclock=%d\nrefresh=%d\nstart=%d\nwidth=%d\nheight=%d\n",
            s->theme, s->h24 ? 24 : 12, s->refresh, s->start, s->width, s->height);
    if (s->units_chosen)
        for (i = 0; i < UNIT_KINDS; i++)
            fprintf(f, "unit.%s=%s\n", unit_kinds[i].key, unit_kinds[i].id[s->units.pick[i]]);
    for (i = 0; i < s->places; i++) {
        const Place *p = &s->place[i];
        fprintf(f, "place=%s|%s|%s|%s|%.4f|%.4f\n", p->name, p->region, p->country, p->code,
                p->lat, p->lon);
    }
    fprintf(f, "current=%d\n", s->current);
    bad = ferror(f);
    return fclose(f) == 0 && !bad;
}

/* ---------------------------------------------------------------- parsing */

/* A list of numbers under a name: v[i], or MISSING. */
typedef struct {
    const Json *next;
} Column;

static Column column(const Json *table, const char *key)
{
    const Json *a = json_get(table, key);
    Column c;
    c.next = a && a->kind == J_ARRAY ? a->child : 0;
    return c;
}

static double number(Column *c)
{
    const Json *j = c->next;
    if (j == 0)
        return MISSING;
    c->next = j->next;
    return j->kind == J_NUMBER ? j->number : MISSING;
}

static const char *string(Column *c)
{
    const Json *j = c->next;
    if (j == 0)
        return 0;
    c->next = j->next;
    return j->kind == J_STRING ? j->text : 0;
}

/* The settings file keeps places on one line with bars between the parts. */
static void copy_name(char *out, size_t size, const char *in)
{
    char *p;
    copy(out, size, in);
    for (p = out; *p; p++)
        if (*p == '|' || (unsigned char)*p < 32)
            *p = ' ';
}

int parse_places(char *json, Place *out, int max)
{
    Json *root = json_parse(json);
    const Json *list = json_get(root, "results"), *j;
    int n = 0;
    if (root == 0)
        return -1;
    for (j = list ? list->child : 0; j && n < max; j = j->next) {
        Place *p = &out[n];
        copy_name(p->name, sizeof p->name, json_text(j, "name"));
        copy_name(p->region, sizeof p->region, json_text(j, "admin1"));
        copy_name(p->country, sizeof p->country, json_text(j, "country"));
        copy_name(p->code, sizeof p->code, json_text(j, "country_code"));
        p->lat = json_number(j, "latitude", MISSING);
        p->lon = json_number(j, "longitude", MISSING);
        if (p->name[0] && HAS(p->lat) && HAS(p->lon))
            n++;
    }
    json_free(root);
    return n;
}

static int code_of(double v)
{
    return HAS(v) ? (int)v : -1;
}

int parse_forecast(char *json, Report *r)
{
    Json *root = json_parse(json);
    const Json *now = json_get(root, "current"), *h = json_get(root, "hourly"),
               *d = json_get(root, "daily");
    double offset;
    int i;

    if (now == 0 || h == 0 || d == 0) {
        json_free(root);
        return -1;
    }
    offset = json_number(root, "utc_offset_seconds", 0);
    if (!parse_when(json_text(now, "time"), &r->now.at)) {
        json_free(root);
        return -1;
    }
    r->now.temp = json_number(now, "temperature_2m", MISSING);
    r->now.feels = json_number(now, "apparent_temperature", MISSING);
    r->now.humidity = json_number(now, "relative_humidity_2m", MISSING);
    r->now.rain_mm = json_number(now, "precipitation", MISSING);
    r->now.snow_cm = json_number(now, "snowfall", MISSING);
    r->now.code = code_of(json_number(now, "weather_code", MISSING));
    r->now.wind = json_number(now, "wind_speed_10m", MISSING);
    r->now.wind_from = json_number(now, "wind_direction_10m", MISSING);
    r->now.gust = json_number(now, "wind_gusts_10m", MISSING);
    r->now.uv = json_number(now, "uv_index", MISSING);
    r->now.is_day = json_number(now, "is_day", 1) > 0.5;
    r->now.rain_chance = MISSING;
    r->dew = json_number(now, "dew_point_2m", MISSING);
    r->cloud = json_number(now, "cloud_cover", MISSING);
    r->pressure = json_number(now, "pressure_msl", MISSING);
    r->visibility = json_number(now, "visibility", MISSING);
    {
        /* Days since 1970, then the time of day, then back to UTC. */
        long y = r->now.at.year, m = r->now.at.month, era, yoe, doy;
        if (m <= 2)
            y--;
        era = y / 400;
        yoe = y - era * 400;
        doy = (153 * ((m + 9) % 12) + 2) / 5 + r->now.at.day - 1;
        r->unix_time = (era * 146097.0 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719468) * 86400 +
                       r->now.at.hour * 3600.0 + r->now.at.minute * 60.0 - offset;
    }
    {
        Column t = column(h, "time"), temp = column(h, "temperature_2m"),
               feels = column(h, "apparent_temperature"), hum = column(h, "relative_humidity_2m"),
               pop = column(h, "precipitation_probability"), rain = column(h, "precipitation"),
               snow = column(h, "snowfall"), code = column(h, "weather_code"),
               wind = column(h, "wind_speed_10m"), from = column(h, "wind_direction_10m"),
               gust = column(h, "wind_gusts_10m"), uv = column(h, "uv_index"),
               day = column(h, "is_day");
        r->first_hour = 0;
        for (i = 0; i < MAX_HOURS && t.next; i++) {
            Hour *o = &r->hour[i];
            if (!parse_when(string(&t), &o->at))
                break;
            o->temp = number(&temp);
            o->feels = number(&feels);
            o->humidity = number(&hum);
            o->rain_chance = number(&pop);
            o->rain_mm = number(&rain);
            o->snow_cm = number(&snow);
            o->code = code_of(number(&code));
            o->wind = number(&wind);
            o->wind_from = number(&from);
            o->gust = number(&gust);
            o->uv = number(&uv);
            o->is_day = number(&day) != 0;
            if (o->at.day == r->now.at.day && o->at.month == r->now.at.month &&
                o->at.hour == r->now.at.hour)
                r->first_hour = i;
        }
        r->hours = i;
        if (i > 0)
            r->now.rain_chance = r->hour[r->first_hour].rain_chance;
    }
    {
        Column t = column(d, "time"), code = column(d, "weather_code"),
               hi = column(d, "temperature_2m_max"), lo = column(d, "temperature_2m_min"),
               rise = column(d, "sunrise"), set = column(d, "sunset"),
               rain = column(d, "precipitation_sum"), snow = column(d, "snowfall_sum"),
               pop = column(d, "precipitation_probability_max"), uv = column(d, "uv_index_max"),
               wind = column(d, "wind_speed_10m_max"), gust = column(d, "wind_gusts_10m_max"),
               from = column(d, "wind_direction_10m_dominant"),
               light = column(d, "daylight_duration");
        for (i = 0; i < MAX_DAYS && t.next; i++) {
            Day *o = &r->day[i];
            if (!parse_when(string(&t), &o->at))
                break;
            o->code = code_of(number(&code));
            o->high = number(&hi);
            o->low = number(&lo);
            parse_when(string(&rise), &o->sunrise);
            parse_when(string(&set), &o->sunset);
            o->rain_mm = number(&rain);
            o->snow_cm = number(&snow);
            o->rain_chance = number(&pop);
            o->uv = number(&uv);
            o->wind = number(&wind);
            o->gust = number(&gust);
            o->wind_from = number(&from);
            o->daylight = number(&light);
        }
        r->days = i;
    }
    json_free(root);
    return r->hours > 0 && r->days > 0 ? 1 : -1;
}

int parse_air(char *json, Report *r)
{
    Json *root = json_parse(json);
    const Json *now = json_get(root, "current");
    r->aqi_us = uses_imperial(r->place.code);
    r->aqi = json_number(now, r->aqi_us ? "us_aqi" : "european_aqi", MISSING);
    json_free(root);
    return root ? 1 : -1;
}

/* The weather service breaks its lines at 69 letters. Joins them again, and
   keeps the empty lines and the lines that start a list. */
static void unwrap(char *s)
{
    char *p;
    for (p = s; *p; p++)
        if (*p == '\n' && p > s && p[-1] != '\n' && p[1] != '\n' && p[1] != '*' && p[1] != '-' &&
            p[1] != ' ' && p[1] != 0 && p[1] != '.')
            *p = ' ';
}

int parse_alerts(char *json, Report *r)
{
    Json *root = json_parse(json);
    const Json *list = json_get(root, "features"), *j;
    if (list == 0) {
        json_free(root);
        return -1;
    }
    for (j = list->child; j && r->alerts < MAX_ALERTS; j = j->next) {
        const Json *p = json_get(j, "properties");
        Alert *a = &r->alert[r->alerts];
        const char *event = json_text(p, "event"), *part[3];
        size_t n = 1;
        int i;
        if (event == 0)
            continue;
        copy(a->event, sizeof a->event, event);
        copy(a->severity, sizeof a->severity, json_text(p, "severity"));
        copy(a->area, sizeof a->area, json_text(p, "areaDesc"));
        copy(a->sender, sizeof a->sender, json_text(p, "senderName"));
        if (!parse_when(json_text(p, "ends"), &a->until))
            parse_when(json_text(p, "expires"), &a->until);
        part[0] = json_text(p, "headline");
        part[1] = json_text(p, "description");
        part[2] = json_text(p, "instruction");
        for (i = 0; i < 3; i++)
            n += part[i] ? strlen(part[i]) + 2 : 0;
        a->text = malloc(n);
        if (a->text == 0)
            break;
        a->text[0] = 0;
        for (i = 0; i < 3; i++)
            if (part[i] && *part[i]) {
                if (a->text[0])
                    strcat(a->text, "\n\n");
                strcat(a->text, part[i]);
            }
        unwrap(a->text);
        r->alerts++;
    }
    json_free(root);
    return r->alerts;
}

/* ---------------------------------------------------------------- reading */

static void escape(char *out, int len, const char *in)
{
    int n = 0;
    for (; *in && n < len - 4; in++) {
        unsigned char c = (unsigned char)*in;
        if (isalnum(c) && c < 128)
            out[n++] = c;
        else
            n += sprintf(out + n, "%%%02X", c);
    }
    out[n] = 0;
}

/* A page, or 0 with a sentence that says what went wrong. */
static char *page(const char *host, const char *path, const char *accept, char *err, int errlen)
{
    int status = 0;
    char *text = net_get(host, path, accept, &status, err, errlen);
    if (text == 0 || status == 200)
        return text;
    if (status == 429)
        copy(err, errlen, "The weather service has had too many requests from this internet "
                          "address. Try again later.");
    else {
        char line[160];
        sprintf(line, "%.80s answered with error %d.", host, status);
        copy(err, errlen, line);
    }
    free(text);
    return 0;
}

int find_places(const char *text, Place *out, int max, char *err, int errlen)
{
    char name[400], path[512], *json;
    int n;
    escape(name, sizeof name, text);
    sprintf(path, "/v1/search?name=%s&count=%d&language=en&format=json", name, max);
    json = page("geocoding-api.open-meteo.com", path, "application/json", err, errlen);
    if (json == 0)
        return -1;
    n = parse_places(json, out, max);
    free(json);
    if (n < 0)
        copy(err, errlen, "The place search sent a reply that could not be read.");
    return n;
}

/* Where the National Weather Service sends alerts. */
static int has_alerts(const char *cc)
{
    return strcmp(cc, "US") == 0 || strcmp(cc, "PR") == 0 || strcmp(cc, "GU") == 0 ||
           strcmp(cc, "VI") == 0 || strcmp(cc, "AS") == 0 || strcmp(cc, "MP") == 0;
}

Report *read_weather(const Place *p, char *err, int errlen)
{
    char path[1200], *json, ignored[200];
    Report *r = calloc(1, sizeof *r);
    int ok;
    if (r == 0) {
        copy(err, errlen, "Out of memory.");
        return 0;
    }
    r->place = *p;
    r->aqi = MISSING;
    sprintf(path,
            "/v1/forecast?latitude=%.4f&longitude=%.4f&timezone=auto&forecast_days=%d"
            "&current=temperature_2m,relative_humidity_2m,apparent_temperature,dew_point_2m,"
            "is_day,precipitation,snowfall,weather_code,cloud_cover,pressure_msl,wind_speed_10m,"
            "wind_direction_10m,wind_gusts_10m,visibility,uv_index"
            "&hourly=temperature_2m,apparent_temperature,relative_humidity_2m,"
            "precipitation_probability,precipitation,snowfall,weather_code,wind_speed_10m,"
            "wind_direction_10m,wind_gusts_10m,uv_index,is_day"
            "&daily=weather_code,temperature_2m_max,temperature_2m_min,sunrise,sunset,"
            "daylight_duration,uv_index_max,precipitation_sum,snowfall_sum,"
            "precipitation_probability_max,wind_speed_10m_max,wind_gusts_10m_max,"
            "wind_direction_10m_dominant", p->lat, p->lon, MAX_DAYS);
    json = page("api.open-meteo.com", path, "application/json", err, errlen);
    if (json == 0) {
        free(r);
        return 0;
    }
    ok = parse_forecast(json, r);
    free(json);
    if (ok < 0) {
        copy(err, errlen, "The weather service sent a forecast that could not be read.");
        free(r);
        return 0;
    }
    /* The rest is extra: without it the forecast is still worth showing. */
    sprintf(path, "/v1/air-quality?latitude=%.4f&longitude=%.4f&timezone=auto"
                  "&current=us_aqi,european_aqi", p->lat, p->lon);
    json = page("air-quality-api.open-meteo.com", path, "application/json", ignored,
                sizeof ignored);
    if (json) {
        parse_air(json, r);
        free(json);
    }
    if (has_alerts(p->code)) {
        sprintf(path, "/alerts/active?point=%.4f,%.4f", p->lat, p->lon);
        json = page("api.weather.gov", path, "application/geo+json", r->alerts_error,
                    sizeof r->alerts_error);
        if (json) {
            if (parse_alerts(json, r) >= 0)
                r->alerts_checked = 1;
            else
                copy(r->alerts_error, sizeof r->alerts_error,
                     "The weather service sent alerts that could not be read.");
            free(json);
        }
    }
    return r;
}

void free_report(Report *r)
{
    int i;
    if (r == 0)
        return;
    for (i = 0; i < r->alerts; i++)
        free(r->alert[i].text);
    free(r);
}

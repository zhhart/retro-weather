/* What the app knows: places, units, the forecast and the settings. */
#ifndef DATA_H
#define DATA_H

#define MISSING (-99999.0)
#define HAS(v) ((v) > -99998.0)

#define MAX_HOURS 240
#define MAX_DAYS 10
#define MAX_ALERTS 16
#define MAX_PLACES 24
#define MAX_FOUND 10

typedef struct {
    char name[64];          /* UTF-8, like all text here */
    char region[64];
    char country[48];
    char code[4];           /* "US" */
    double lat, lon;
} Place;

/* Local time at the place. */
typedef struct {
    short year, month, day, hour, minute;
} When;

typedef struct {
    When at;
    double temp, feels, humidity, rain_chance, rain_mm, snow_cm;
    double wind, wind_from, gust, uv;       /* km/h, degrees */
    int code, is_day;
} Hour;

typedef struct {
    When at, sunrise, sunset;
    double high, low, rain_mm, snow_cm, rain_chance, uv, wind, gust, wind_from, daylight;
    int code;
} Day;

typedef struct {
    char event[80], severity[16], area[256], sender[64];
    char *text;             /* headline, description and advice */
    When until;
} Alert;

typedef struct {
    Place place;
    Hour now;
    double dew, cloud, pressure, visibility;    /* C, %, hPa, m */
    double aqi;
    int aqi_us;
    double unix_time;       /* of the current conditions */
    int hours, days, alerts;
    int first_hour;         /* the hour it is now, in hour[] */
    int alerts_checked;     /* 0 outside the US or when the check failed */
    char alerts_error[160];
    Hour hour[MAX_HOURS];
    Day day[MAX_DAYS];
    Alert alert[MAX_ALERTS];
} Report;

/* ------------------------------------------------------------------ units */

enum { U_TEMP, U_WIND, U_PRESSURE, U_RAIN, U_DISTANCE, UNIT_KINDS };

typedef struct {
    const char *key, *title;
    int count;
    const char *id[4], *label[4];
} UnitKind;

extern const UnitKind unit_kinds[UNIT_KINDS];

typedef struct {
    int pick[UNIT_KINDS];
} Units;

void units_preset(Units *u, int imperial);
int uses_imperial(const char *country_code);

/* These write "--" for a missing value and return out. All take metric. */
char *temp_text(char *out, const Units *u, double c);      /* 72 and a degree sign */
char *wind_text(char *out, const Units *u, double kmh);
char *pressure_text(char *out, const Units *u, double hpa);
char *rain_text(char *out, const Units *u, double mm);
char *snow_text(char *out, const Units *u, double cm);
char *distance_text(char *out, const Units *u, double metres);
char *percent_text(char *out, double v);
double temp_in(const Units *u, double c);

/* ------------------------------------------------------------------ words */

const char *sky_text(int code);
const char *compass(double degrees);
const char *uv_word(double uv);
const char *aqi_word(double aqi, int us);
const char *moon_word(double unix_time, double *lit, int *waxing);
int parse_when(const char *iso, When *w);
int weekday(const When *w);                 /* 0 is Sunday */
extern const char *const weekday_names[7];
extern const char *const month_names[12];
char *clock_text(char *out, const When *w, int h24);        /* 3:05pm */
char *hour_text(char *out, const When *w, int h24);         /* 3pm */
char *duration_text(char *out, double seconds);
char *place_text(char *out, int len, const Place *p);

/* --------------------------------------------------------------- settings */

enum { START_LAST, START_FIRST, START_PLACES };

typedef struct {
    Units units;
    int units_chosen;       /* 0: follow the country of the first place */
    int theme, h24, start;
    int refresh;            /* minutes, 0 for never */
    int width, height;
    int places, current;    /* current is -1 without a place */
    Place place[MAX_PLACES];
} Settings;

void settings_default(Settings *s);
int settings_load(Settings *s, const char *file);
int settings_save(const Settings *s, const char *file);
int same_place(const Place *a, const Place *b);
/* Adds the place, or finds it, and makes it the current one. 0 when full. */
int settings_choose(Settings *s, const Place *p);
void settings_remove(Settings *s, int index);

/* ---------------------------------------------------------------- reading */

/* Each returns a count or 1, or -1 with a sentence in err. */
int find_places(const char *text, Place *out, int max, char *err, int errlen);
Report *read_weather(const Place *p, char *err, int errlen);
void free_report(Report *r);

/* The parts of the above that turn a reply into data, for the tests. */
int parse_places(char *json, Place *out, int max);
int parse_forecast(char *json, Report *r);
int parse_air(char *json, Report *r);
int parse_alerts(char *json, Report *r);

#endif

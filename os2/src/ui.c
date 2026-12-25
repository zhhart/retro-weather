#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "system.h"
#include "theme.h"
#include "ui.h"
#include "version.h"

enum { DO_NOTHING, DO_PAGE, DO_REFRESH, DO_FIELD, DO_SEARCH, DO_FOUND, DO_PLACE, DO_REMOVE,
       DO_ALERT, DO_THEME, DO_UNIT, DO_CLOCK, DO_EVERY, DO_START, DO_SCROLLBAR };

/* Places on the screen that react to a click. Painting fills the list. */
typedef struct {
    Rect r;
    int action, arg;
} Spot;

#define MAX_SPOTS 160

static Settings set;
static char set_file[300];
static Report *report;
static int page_now, changed;
static Spot spots[MAX_SPOTS];
static int spot_count, hot_action, hot_arg;

static char typed[128];
static int cursor, typing;          /* cursor counts bytes */
static Place found[MAX_FOUND];
static int found_count, found_pick;
static char found_note[256];

static char problem[256];
static int want_weather, want_search, busy_weather, busy_search;
static unsigned long clock_ms, loaded_ms, tried_ms;
static int ever_tried;

static int scroll, scroll_max, scroll_page;
static Rect scroll_bar;
static int dragging, alert_pick;
static double ticker_x;
static unsigned long ticker_ms;

static const int every_choice[5] = { 0, 5, 15, 30, 60 };

static const Theme *look(void)
{
    return &themes[set.theme >= 0 && set.theme < THEMES ? set.theme : 0];
}

static const Place *here(void)
{
    return set.current >= 0 ? &set.place[set.current] : 0;
}

static void save(void)
{
    settings_save(&set, set_file);
}

const Settings *ui_settings(void)
{
    return &set;
}

int ui_changed(void)
{
    int was = changed;
    changed = 0;
    return was;
}

int ui_current_page(void)
{
    return page_now;
}

/* ------------------------------------------------------------------- work */

void job_run(Job *job)
{
    job->error[0] = 0;
    job->report = 0;
    if (job->search)
        job->count = find_places(job->text, job->found, MAX_FOUND, job->error,
                                 sizeof job->error);
    else
        job->report = read_weather(&job->place, job->error, sizeof job->error);
}

void ui_refresh(void)
{
    if (here())
        want_weather = 1;
    changed = 1;
}

int ui_job(Job *job)
{
    if (want_search && !busy_search) {
        memset(job, 0, sizeof *job);
        job->search = 1;
        strcpy(job->text, typed);
        want_search = 0;
        busy_search = 1;
        changed = 1;
        return 1;
    }
    if (want_weather && !busy_weather && here()) {
        memset(job, 0, sizeof *job);
        job->place = *here();
        want_weather = 0;
        busy_weather = 1;
        tried_ms = clock_ms;
        ever_tried = 1;
        changed = 1;
        return 1;
    }
    return 0;
}

void ui_done(Job *job)
{
    changed = 1;
    if (job->search) {
        busy_search = 0;
        found_count = job->count > 0 ? job->count : 0;
        found_pick = 0;
        memcpy(found, job->found, sizeof found);
        if (job->count < 0)
            strcpy(found_note, job->error);
        else if (job->count == 0)
            sprintf(found_note, "No place called \"%s\" was found.", job->text);
        else
            found_note[0] = 0;
        return;
    }
    busy_weather = 0;
    /* The place may have changed while this was on its way. */
    if (here() == 0 || !same_place(here(), &job->place)) {
        free_report(job->report);
        job->report = 0;
        return;
    }
    if (job->report) {
        free_report(report);
        report = job->report;
        job->report = 0;
        problem[0] = 0;
        loaded_ms = clock_ms;
        if (alert_pick >= report->alerts)
            alert_pick = 0;
    } else {
        strcpy(problem, job->error);
    }
}

void ui_tick(unsigned long ms)
{
    unsigned long wait = set.refresh * 60000UL;
    clock_ms = ms;
    /* After a failure it tries again sooner. */
    if (problem[0] && wait > 5 * 60000UL)
        wait = 5 * 60000UL;
    if (set.refresh && ever_tried && !busy_weather && !want_weather && here() &&
        ms - tried_ms >= wait)
        ui_refresh();
}

static void go_to(int index)
{
    if (index < 0 || index >= set.places)
        return;
    set.current = index;
    free_report(report);
    report = 0;
    problem[0] = 0;
    alert_pick = 0;
    save();
    ui_page(PAGE_OVERVIEW);
    ui_refresh();
}

static void choose_found(int index)
{
    if (index < 0 || index >= found_count)
        return;
    if (!settings_choose(&set, &found[index])) {
        strcpy(found_note, "The list of places is full. Remove one first.");
        found_count = 0;
        changed = 1;
        return;
    }
    found_count = 0;
    typed[0] = 0;
    cursor = 0;
    typing = 0;
    go_to(set.current);
}

static void search(void)
{
    char *p = typed;
    while (*p == ' ')
        p++;
    ui_page(PAGE_PLACES);
    if (*p == 0) {
        typing = 1;
        return;
    }
    /* A second Enter takes the first result. */
    found_count = 0;
    found_note[0] = 0;
    want_search = 1;
    typing = 1;
    changed = 1;
}

void ui_start(const char *settings_file)
{
    strcpy(set_file, settings_file);
    settings_load(&set, settings_file);
    page_now = here() ? PAGE_OVERVIEW : PAGE_PLACES;
    if (here() && set.start == START_PLACES)
        page_now = PAGE_PLACES;
    typing = here() == 0;
    want_weather = here() != 0;
    changed = 1;
}

void ui_stop(int width, int height)
{
    set.width = width;
    set.height = height;
    save();
    free_report(report);
    report = 0;
}

/* ------------------------------------------------------------------ parts */

static void spot(Rect r, int action, int arg)
{
    if (spot_count < MAX_SPOTS) {
        spots[spot_count].r = r;
        spots[spot_count].action = action;
        spots[spot_count++].arg = arg;
    }
}

static int is_hot(int action, int arg)
{
    return hot_action == action && hot_arg == arg;
}

static void button(Canvas *c, Rect r, const char *label, int action, int arg, int on)
{
    draw_button(c, look(), r, label, on ? B_ON : is_hot(action, arg) ? B_HOT : B_NORMAL);
    spot(r, action, arg);
}

/* Shows r's part of a longer list: keeps the scroll place within reach. */
static void scrollable(Canvas *c, Rect r, int total, int shown)
{
    if (shown < 0)          /* a window too small for the list */
        shown = 0;
    scroll_max = total > shown ? total - shown : 0;
    scroll_page = shown > 1 ? shown - 1 : 1;
    if (scroll > scroll_max)
        scroll = scroll_max;
    if (scroll < 0)
        scroll = 0;
    scroll_bar = r;
    if (scroll_max) {
        draw_scrollbar(c, look(), r, total, shown, scroll);
        spot(r, DO_SCROLLBAR, 0);
    }
}

static void pair(Canvas *c, Rect r, const char *label, const char *value)
{
    const Theme *t = look();
    int w = text_width(F_BOLD + t->fonts, value);
    draw_text_in(c, t, F_TEXT, rect(r.x, r.y, r.w - w - 6, r.h), -1, t->dim, label);
    draw_text_in(c, t, F_BOLD, r, 1, t->text, value);
}

static void day_name(char *out, int index, const When *w)
{
    strcpy(out, index == 0 ? "Today" : index == 1 ? "Tomorrow" : weekday_names[weekday(w)]);
}

static void date_text(char *out, const When *w)
{
    sprintf(out, "%d %s", w->day, w->month ? month_names[w->month - 1] : "");
}

/* ---------------------------------------------------------------- sidebar */

static void sidebar(Canvas *c, Rect r)
{
    const Theme *t = look();
    const Units *u = &set.units;
    char a[64], b[64], s[160];
    double lit;
    int waxing, y = r.y, row = 18, w;
    const char *moon;
    Rect in;

    in = draw_panel(c, t, rect(r.x, y, r.w, 172), "Current Conditions");
    draw_text_in(c, t, F_BOLD, rect(in.x, in.y, in.w, 16), -1, t->text, report->place.name);
    sprintf(s, "Local time %s", clock_text(a, &report->now.at, set.h24));
    draw_text_in(c, t, F_SMALL, rect(in.x, in.y + 16, in.w, 14), -1, t->dim, s);
    draw_sky(c, t, in.x, in.y + 30, 78, report->now.code, report->now.is_day);
    temp_text(a, u, report->now.temp);
    draw_text(c, t, F_HUGE, in.x + 86, in.y + 28, t->text, a);
    w = text_width(F_HUGE + t->fonts, a);
    if (HAS(report->now.temp))
        draw_text(c, t, F_BOLD, in.x + 86 + w, in.y + 37, t->accent, u->pick[U_TEMP] ? "C" : "F");
    sprintf(s, "Feels like %s", temp_text(a, u, report->now.feels));
    draw_text_in(c, t, F_TEXT, rect(in.x + 88, in.y + 86, in.w - 88, 16), -1, t->dim, s);
    draw_text_in(c, t, F_BOLD, rect(in.x, in.y + 106, in.w, 16), -1, t->text,
                 sky_text(report->now.code));
    w = in.x;
    draw_text(c, t, F_TEXT, w, in.y + 122, t->dim, "High ");
    w += text_width(F_TEXT + t->fonts, "High ");
    draw_text(c, t, F_BOLD, w, in.y + 122, t->accent, temp_text(a, u, report->day[0].high));
    w += text_width(F_BOLD + t->fonts, a) + 12;
    draw_text(c, t, F_TEXT, w, in.y + 122, t->dim, "Low ");
    w += text_width(F_TEXT + t->fonts, "Low ");
    draw_text(c, t, F_BOLD, w, in.y + 122, t->cool, temp_text(a, u, report->day[0].low));
    y += 180;

    in = draw_panel(c, t, rect(r.x, y, r.w, 36 + 10 * row), "Details");
#define ROW(label, value) (pair(c, rect(in.x, in.y, in.w, row), label, value), in.y += row)
    sprintf(s, "%s %s", wind_text(a, u, report->now.wind), compass(report->now.wind_from));
    ROW("Wind", s);
    ROW("Gusts", wind_text(a, u, report->now.gust));
    ROW("Humidity", percent_text(a, report->now.humidity));
    ROW("Dew point", temp_text(a, u, report->dew));
    ROW("Pressure", pressure_text(a, u, report->pressure));
    ROW("Visibility", distance_text(a, u, report->visibility));
    ROW("Cloud cover", percent_text(a, report->cloud));
    if (HAS(report->now.uv))
        sprintf(s, "%.0f %s", report->now.uv, uv_word(report->now.uv));
    ROW("UV index", HAS(report->now.uv) ? s : "--");
    if (HAS(report->aqi))
        sprintf(s, "%.0f %s", report->aqi, aqi_word(report->aqi, report->aqi_us));
    ROW("Air quality", HAS(report->aqi) ? s : "--");
    sprintf(s, "%s, %s", percent_text(a, report->day[0].rain_chance),
            rain_text(b, u, report->day[0].rain_mm));
    ROW("Rain today", s);
    y += 44 + 10 * row;

    if (y + 36 + 4 * row > r.y + r.h)
        return;
    in = draw_panel(c, t, rect(r.x, y, r.w, 36 + 4 * row), "Sun and Moon");
    ROW("Sunrise", clock_text(a, &report->day[0].sunrise, set.h24));
    ROW("Sunset", clock_text(a, &report->day[0].sunset, set.h24));
    ROW("Daylight", duration_text(a, report->day[0].daylight));
    moon = moon_word(report->unix_time, &lit, &waxing);
    sprintf(s, "%s %.0f%%", moon, lit * 100);
    draw_moon(c, in.x + 44, in.y + row / 2.0, 6, lit, waxing);
    ROW("Moon", s);
#undef ROW
}

/* ------------------------------------------------------------------ pages */

static void overview(Canvas *c, Rect r)
{
    const Theme *t = look();
    const Units *u = &set.units;
    char a[64], s[128];
    int i, n, w, x, y = r.y, h;

    if (report->alerts) {
        Rect bar = rect(r.x, y, r.w, 26);
        if (t->look == LOOK_WARP) {
            fill(c, bar, is_hot(DO_PAGE, PAGE_ALERTS) ? 0xFFF4C8 : 0xFFE9A8);
            fill(c, rect(bar.x, bar.y, 5, bar.h), t->warn);
        } else {
            round_shade(c, bar, 5, 15, 0xE05030, 0x9A1C10, 1);
        }
        if (report->alerts > 1)
            sprintf(s, "%s, and %d more", report->alert[0].event, report->alerts - 1);
        else
            strcpy(s, report->alert[0].event);
        draw_text_in(c, t, F_BOLD, rect(bar.x + 14, bar.y, bar.w - 90, bar.h), -1,
                     t->look == LOOK_WARP ? t->warn : t->text, s);
        draw_text_in(c, t, F_TEXT, rect(bar.x, bar.y, bar.w - 10, bar.h), 1, t->text, "Read more");
        spot(bar, DO_PAGE, PAGE_ALERTS);
        y += 34;
    }

    draw_heading(c, t, rect(r.x, y, r.w, 22), "Next Hours");
    y += 28;
    n = (r.w + 6) / 72;
    if (n > 14)
        n = 14;
    if (n > report->hours - report->first_hour)
        n = report->hours - report->first_hour;
    h = 108;
    for (i = 0; i < n; i++) {
        const Hour *o = &report->hour[report->first_hour + i];
        Rect card;
        x = r.x + (r.w + 6) * i / n;
        w = r.x + (r.w + 6) * (i + 1) / n - 6 - x;
        card = rect(x, y, w, h);
        draw_card(c, t, card, i == 0);
        draw_text_in(c, t, F_BOLD, rect(x + 2, y + 4, w - 4, 16), 0, t->text,
                     i ? hour_text(a, &o->at, set.h24) : "Now");
        draw_sky(c, t, x + (w - 46) / 2, y + 21, 46, o->code, o->is_day);
        /* The first card is "now", so it agrees with the big number. */
        draw_text_in(c, t, F_HEAD, rect(x + 2, y + 68, w - 4, 20), 0, t->text,
                     temp_text(a, u, i ? o->temp : report->now.temp));
        draw_text_in(c, t, F_SMALL, rect(x + 2, y + 88, w - 4, 14), 0, t->cool,
                     percent_text(a, o->rain_chance));
    }
    y += h + 10;

    draw_heading(c, t, rect(r.x, y, r.w, 22), "Extended Forecast");
    y += 28;
    n = (r.w + 6) / 98;
    if (n > report->days)
        n = report->days;
    h = r.y + r.h - y;
    if (h > 214)
        h = 214;
    if (h < 100 || n < 1)
        return;
    for (i = 0; i < n; i++) {
        const Day *d = &report->day[i];
        int hw, cy;
        x = r.x + (r.w + 6) * i / n;
        w = r.x + (r.w + 6) * (i + 1) / n - 6 - x;
        draw_card(c, t, rect(x, y, w, h), 0);
        day_name(s, i, &d->at);
        if (t->look == LOOK_WARP) {
            fill(c, rect(x + 1, y + 1, w - 2, 18), 0x5A7FB0);
            draw_text_in(c, t, F_BOLD, rect(x + 3, y + 1, w - 6, 18), 0, 0xFFFFFF, s);
        } else {
            round_shade(c, rect(x + 1, y + 1, w - 2, 19), 5, 3, 0xFFC860, 0xD96A00, 1);
            draw_text_in(c, t, F_BOLD, rect(x + 3, y + 1, w - 6, 18), 0, t->head_text, s);
        }
        date_text(s, &d->at);
        draw_text_in(c, t, F_SMALL, rect(x + 2, y + 21, w - 4, 14), 0, t->dim, s);
        cy = y + 34;
        if (h >= 160) {
            draw_sky(c, t, x + (w - 60) / 2, cy, 60, d->code, 1);
            cy += 62;
            draw_text_in(c, t, F_SMALL, rect(x + 3, cy, w - 6, 14), 0, t->text, sky_text(d->code));
            cy += 18;
        }
        temp_text(a, u, d->high);
        temp_text(s, u, d->low);
        hw = text_width(F_HEAD + t->fonts, a);
        cy += 2;
        {
            int all = hw + 8 + text_width(F_BOLD + t->fonts, s), tx = x + (w - all) / 2;
            draw_text(c, t, F_HEAD, tx, cy, t->accent, a);
            draw_text(c, t, F_BOLD, tx + hw + 8, cy + 2, t->cool, s);
        }
        cy += 24;
        if (cy + 14 <= y + h - 4) {
            int snow = HAS(d->snow_cm) && d->snow_cm >= 0.1;
            sprintf(s, "%s %s", snow ? "Snow" : "Rain", percent_text(a, d->rain_chance));
            draw_text_in(c, t, F_SMALL, rect(x + 3, cy, w - 6, 14), 0, t->dim, s);
            cy += 16;
        }
        if (cy + 14 <= y + h - 4) {
            if (HAS(d->snow_cm) && d->snow_cm >= 0.1)
                snow_text(s, u, d->snow_cm);
            else
                rain_text(s, u, d->rain_mm);
            draw_text_in(c, t, F_SMALL, rect(x + 3, cy, w - 6, 14), 0, t->dim, s);
            cy += 16;
        }
        if (cy + 14 <= y + h - 4) {
            sprintf(s, "Wind %s", wind_text(a, u, d->wind));
            draw_text_in(c, t, F_SMALL, rect(x + 3, cy, w - 6, 14), 0, t->dim, s);
        }
    }
}

/* Temperature as a line and the chance of rain as bars, for 24 hours. */
static void graph(Canvas *c, Rect r)
{
    const Theme *t = look();
    char s[64];
    double lo = 1e9, hi = -1e9, px = 0, py = 0;
    int i, n = 24, had = 0, first = report->first_hour + scroll;
    Rect in = draw_panel(c, t, r, 0);
    if (first + n > report->hours)
        n = report->hours - first;
    for (i = 0; i < n; i++) {
        double v = report->hour[first + i].temp;
        if (HAS(v)) {
            lo = v < lo ? v : lo;
            hi = v > hi ? v : hi;
        }
    }
    if (n < 2 || lo > hi)
        return;
    if (hi - lo < 4) {
        lo -= 2;
        hi += 2;
    }
    for (i = 0; i < n; i++) {
        const Hour *o = &report->hour[first + i];
        double x = in.x + in.w * (i + 0.5) / n;
        int low = in.y + in.h - 16;
        if (HAS(o->rain_chance) && o->rain_chance > 0) {
            int bar = (int)(o->rain_chance * (low - in.y - 24) / 100);
            fill(c, rect((int)x - in.w / n / 2 + 1, low - bar, in.w / n - 2, bar),
                 t->look == LOOK_WARP ? 0xA8C4E4 : 0x3E78E0);
        }
        if (i % 3 == 0)
            draw_text_in(c, t, F_SMALL, rect((int)x - 24, low + 2, 48, 14), 0, t->dim,
                         hour_text(s, &o->at, set.h24));
    }
    for (i = 0; i < n; i++) {
        const Hour *o = &report->hour[first + i];
        double x = in.x + in.w * (i + 0.5) / n, y;
        if (!HAS(o->temp)) {
            had = 0;
            continue;
        }
        y = in.y + 20 + (hi - o->temp) / (hi - lo) * (in.h - 48);
        if (had)
            line(c, px, py, x, y, 2.2, t->graph);
        px = x;
        py = y;
        had = 1;
    }
    for (i = 0; i < n; i += 3) {
        const Hour *o = &report->hour[first + i];
        double x = in.x + in.w * (i + 0.5) / n, y;
        if (!HAS(o->temp))
            continue;
        y = in.y + 20 + (hi - o->temp) / (hi - lo) * (in.h - 48);
        disc(c, x, y, 3.2, t->graph);
        draw_text_in(c, t, F_BOLD, rect((int)x - 24, (int)y - 21, 48, 16), 0, t->text,
                     temp_text(s, &set.units, o->temp));
    }
}

static void hourly(Canvas *c, Rect r)
{
    const Theme *t = look();
    const Units *u = &set.units;
    static const char *const head[7] = { "Time", "", "Temp", "Feels", "Rain", "Wind", "Humidity" };
    static const double at[8] = { 0, 0.15, 0.42, 0.51, 0.60, 0.69, 0.86, 1 };
    char a[64], s[128];
    int i, k, total, shown, row = 26, gh = r.h > 330 ? 150 : 110, y, w = r.w - 22;
    Rect list = rect(r.x, r.y + gh + 32, r.w, r.h - gh - 32);

    total = report->hours - report->first_hour;
    if (total > 72)
        total = 72;
    shown = list.h / row;
    /* The bar first: it settles which hour is at the top. */
    scrollable(c, rect(r.x + r.w - 14, list.y, 14, shown * row), total, shown);
    graph(c, rect(r.x, r.y, r.w, gh));
    for (k = 0; k < 7; k++)
        draw_text_in(c, t, F_BOLD, rect(r.x + 8 + (int)(w * at[k]), r.y + gh + 10,
                     (int)(w * (at[k + 1] - at[k])) - 4, 18), -1, t->accent, head[k]);
    for (i = 0; i < shown && scroll + i < total; i++) {
        const Hour *o = &report->hour[report->first_hour + scroll + i];
        y = list.y + i * row;
        if (i & 1)
            round_shade(c, rect(r.x, y, w + 4, row), 3, 15, 0xFFFFFF, 0xFFFFFF,
                        t->look == LOOK_WARP ? 0.35 : 0.08);
#define COL(k, font, color, s) draw_text_in(c, t, font, rect(r.x + 8 + (int)(w * at[k]), y, \
                     (int)(w * (at[(k) + 1] - at[k])) - 4, row), -1, color, s)
        sprintf(s, "%s %s", weekday_names[weekday(&o->at)], hour_text(a, &o->at, set.h24));
        COL(0, F_TEXT, t->text, scroll + i ? s : "Now");
        draw_sky(c, t, r.x + 8 + (int)(w * at[1]), y + 1, 24, o->code, o->is_day);
        draw_text_in(c, t, F_TEXT, rect(r.x + 38 + (int)(w * at[1]), y,
                     (int)(w * (at[2] - at[1])) - 34, row), -1, t->text, sky_text(o->code));
        COL(2, F_BOLD, t->text, temp_text(a, u, o->temp));
        COL(3, F_TEXT, t->dim, temp_text(a, u, o->feels));
        COL(4, F_TEXT, t->cool, percent_text(a, o->rain_chance));
        sprintf(s, "%s %s", wind_text(a, u, o->wind), compass(o->wind_from));
        COL(5, F_TEXT, t->text, s);
        COL(6, F_TEXT, t->dim, percent_text(a, o->humidity));
#undef COL
    }
}

static void daily(Canvas *c, Rect r)
{
    const Theme *t = look();
    const Units *u = &set.units;
    double lo = 1e9, hi = -1e9;
    char a[64], b[64], s[160];
    int i, n = report->days, row = 48, shown, w = r.w - 20;

    for (i = 0; i < n; i++) {
        if (HAS(report->day[i].low) && report->day[i].low < lo)
            lo = report->day[i].low;
        if (HAS(report->day[i].high) && report->day[i].high > hi)
            hi = report->day[i].high;
    }
    shown = r.h / row;
    scrollable(c, rect(r.x + r.w - 14, r.y, 14, shown * row), n, shown);
    for (i = 0; i < shown && scroll + i < n; i++) {
        const Day *d = &report->day[scroll + i];
        int y = r.y + i * row, x = r.x + 10, bar = w / 5, bx = r.x + (int)(w * 0.50),
            last = r.x + (int)(w * 0.80);
        draw_card(c, t, rect(r.x, y, w, row - 5), 0);
        day_name(s, scroll + i, &d->at);
        draw_text_in(c, t, F_BOLD, rect(x, y + 5, 84, 16), -1, t->text, s);
        date_text(s, &d->at);
        draw_text_in(c, t, F_SMALL, rect(x, y + 22, 84, 14), -1, t->dim, s);
        draw_sky(c, t, x + 84, y + 2, 40, d->code, 1);
        draw_text_in(c, t, F_TEXT, rect(x + 130, y + 4, bx - x - 180, 16), -1, t->text,
                     sky_text(d->code));
        sprintf(s, "%s, %s", percent_text(a, d->rain_chance),
                HAS(d->snow_cm) && d->snow_cm >= 0.1 ? snow_text(b, u, d->snow_cm)
                                                     : rain_text(b, u, d->rain_mm));
        draw_text_in(c, t, F_SMALL, rect(x + 130, y + 22, bx - x - 180, 14), -1, t->cool, s);
        draw_text_in(c, t, F_BOLD, rect(bx - 44, y, 38, row - 5), 1, t->cool,
                     temp_text(a, u, d->low));
        if (HAS(d->low) && HAS(d->high) && hi > lo) {
            int x0 = bx + (int)((d->low - lo) / (hi - lo) * bar),
                x1 = bx + (int)((d->high - lo) / (hi - lo) * bar);
            round_shade(c, rect(bx, y + 18, bar, 8), 4, 15, 0, 0, 0.25);
            round_shade(c, rect(x0, y + 18, x1 - x0 < 8 ? 8 : x1 - x0, 8), 4, 15, 0xFFD060,
                        0xE87810, 1);
        }
        draw_text_in(c, t, F_HEAD, rect(bx + bar + 8, y, 50, row - 5), -1, t->accent,
                     temp_text(a, u, d->high));
        sprintf(s, "%s %s", wind_text(a, u, d->wind), compass(d->wind_from));
        draw_text_in(c, t, F_TEXT, rect(last, y + 4, r.x + w - last - 6, 16), -1, t->text, s);
        sprintf(s, "%s to %s", clock_text(a, &d->sunrise, set.h24),
                clock_text(b, &d->sunset, set.h24));
        draw_text_in(c, t, F_SMALL, rect(last, y + 22, r.x + w - last - 6, 14), -1, t->dim, s);
    }
}

static void note(Canvas *c, Rect r, const char *head, const char *body)
{
    const Theme *t = look();
    draw_text_in(c, t, F_HEAD, rect(r.x, r.y, r.w, 22), -1, t->text, head);
    text_lines(c, F_TEXT + t->fonts, rect(r.x, r.y + 30, r.w > 620 ? 620 : r.w, r.h - 30), 0,
               t->dim, body);
}

static void alerts(Canvas *c, Rect r)
{
    const Theme *t = look();
    const Alert *a;
    char s[300], when[32];
    int i, side = 210, shown, total;
    Rect in, body;

    if (report->alerts == 0) {
        if (report->alerts_error[0])
            note(c, r, "Alerts could not be checked", report->alerts_error);
        else if (report->alerts_checked)
            note(c, r, "No active alerts", "The US National Weather Service has no watches, "
                 "warnings or advisories for this place right now.");
        else
            note(c, r, "No alerts for this place", "Alerts come from the US National Weather "
                 "Service, which only covers the United States and its territories.");
        return;
    }
    for (i = 0; i < report->alerts && (i + 1) * 44 <= r.h; i++) {
        Rect row = rect(r.x, r.y + i * 44, side - 10, 40);
        a = &report->alert[i];
        draw_card(c, t, row, i == alert_pick);
        fill(c, rect(row.x + 5, row.y + 7, 4, row.h - 14),
             strcmp(a->severity, "Extreme") == 0 ? 0xC00040 : strcmp(a->severity, "Severe") == 0
             ? 0xE03010 : strcmp(a->severity, "Moderate") == 0 ? 0xF09010 : 0xD8C020);
        draw_text_in(c, t, F_BOLD, rect(row.x + 15, row.y + 4, row.w - 20, 16), -1, t->text,
                     a->event);
        if (a->until.year) {
            sprintf(s, "Until %s %s", weekday_names[weekday(&a->until)],
                    clock_text(when, &a->until, set.h24));
            draw_text_in(c, t, F_SMALL, rect(row.x + 15, row.y + 22, row.w - 20, 14), -1, t->dim,
                         s);
        }
        spot(row, DO_ALERT, i);
    }
    a = &report->alert[alert_pick];
    in = draw_panel(c, t, rect(r.x + side, r.y, r.w - side, r.h), a->event);
    draw_text_in(c, t, F_SMALL, rect(in.x, in.y, in.w, 14), -1, t->dim, a->area);
    draw_text_in(c, t, F_SMALL, rect(in.x, in.y + 14, in.w, 14), -1, t->dim, a->sender);
    body = rect(in.x, in.y + 36, in.w - 22, in.h - 36);
    total = text_lines(0, F_TEXT + t->fonts, body, 0, 0, a->text);
    shown = body.h / (text_height(F_TEXT + t->fonts) + 2);
    scrollable(c, rect(in.x + in.w - 14, body.y, 14, body.h), total, shown);
    body.h = shown * (text_height(F_TEXT + t->fonts) + 2);
    text_lines(c, F_TEXT + t->fonts, body, scroll, t->text, a->text);
}

static void places(Canvas *c, Rect r)
{
    const Theme *t = look();
    char s[200];
    int i, half = (r.w - 14) / 2, y, row = 28, shown;
    Rect in = draw_panel(c, t, rect(r.x, r.y, half, r.h), "Search Results");

    y = in.y;
    if (busy_search || want_search) {
        draw_text_in(c, t, F_TEXT, rect(in.x, y, in.w, 20), -1, t->dim, "Searching...");
    } else if (found_count) {
        for (i = 0; i < found_count && y + row <= in.y + in.h; i++, y += row) {
            Rect line = rect(in.x - 4, y, in.w + 8, row - 2);
            draw_row(c, t, line, i == found_pick, is_hot(DO_FOUND, i));
            place_text(s, sizeof s, &found[i]);
            draw_text_in(c, t, F_TEXT, rect(in.x + 2, y, in.w - 4, row - 2), -1, t->text, s);
            spot(line, DO_FOUND, i);
        }
        if (y + 34 < in.y + in.h)
            text_lines(c, F_SMALL + t->fonts, rect(in.x, y + 8, in.w, 40), 0, t->dim,
                       "Click a place, or press Enter for the marked one.");
    } else {
        text_lines(c, F_TEXT + t->fonts, rect(in.x, y, in.w, in.h), 0, t->dim,
                   found_note[0] ? found_note
                   : "Type a city or a postal code in the field at the top and press Enter.");
    }

    in = draw_panel(c, t, rect(r.x + half + 14, r.y, r.w - half - 14, r.h), "Saved Places");
    if (set.places == 0)
        text_lines(c, F_TEXT + t->fonts, in, 0, t->dim, "Places you choose are kept here.");
    shown = in.h / row;
    scrollable(c, rect(in.x + in.w - 14, in.y, 14, shown * row), set.places, shown);
    if (scroll_max)
        in.w -= 20;
    for (i = 0; i < shown && scroll + i < set.places; i++) {
        int k = scroll + i;
        Rect line = rect(in.x - 4, in.y + i * row, in.w - 62, row - 2);
        draw_row(c, t, line, k == set.current, is_hot(DO_PLACE, k));
        place_text(s, sizeof s, &set.place[k]);
        draw_text_in(c, t, F_TEXT, rect(in.x + 2, line.y, line.w - 10, line.h), -1, t->text, s);
        spot(line, DO_PLACE, k);
        button(c, rect(in.x + in.w - 60, line.y + 2, 60, row - 6), "Remove", DO_REMOVE, k, 0);
    }
}

/* A row of the settings: a label and buttons, of which one is pressed. */
static int choices(Canvas *c, Rect r, const char *label, int action, int base, int n,
                   const char *const *names, int on)
{
    const Theme *t = look();
    int i, x = r.x + 130;
    draw_text_in(c, t, F_BOLD, rect(r.x, r.y, 126, 24), -1, t->text, label);
    for (i = 0; i < n; i++) {
        int w = text_width(F_BOLD + t->fonts, names[i]) + 24;
        if (w < 56)
            w = 56;
        button(c, rect(x, r.y, w, 24), names[i], action, base + i, i == on);
        x += w + 6;
    }
    return r.y + (r.h > 380 ? 34 : 29);
}

static void settings(Canvas *c, Rect r)
{
    static const char *const clocks[2] = { "12-hour", "24-hour" };
    static const char *const every[5] = { "Never", "5 min", "15 min", "30 min", "60 min" };
    static const char *const starts[3] = { "Last place", "First place", "List of places" };
    const Theme *t = look();
    const char *names[THEMES];
    int i, on = -1, end = r.y + r.h;

    for (i = 0; i < THEMES; i++)
        names[i] = themes[i].name;
    r.y = choices(c, r, "Theme", DO_THEME, 0, THEMES, names, (int)(t - themes));
    draw_text_in(c, t, F_SMALL, rect(r.x + 130, r.y - 4, r.w - 130, 14), -1, t->dim, t->about);
    r.y += 18;
    for (i = 0; i < UNIT_KINDS; i++)
        r.y = choices(c, r, unit_kinds[i].title, DO_UNIT, i * 10, unit_kinds[i].count,
                      unit_kinds[i].label, set.units.pick[i]);
    r.y = choices(c, r, "Clock", DO_CLOCK, 0, 2, clocks, set.h24);
    for (i = 0; i < 5; i++)
        if (set.refresh == every_choice[i])
            on = i;
    r.y = choices(c, r, "Refresh every", DO_EVERY, 0, 5, every, on);
    r.y = choices(c, r, "Start with", DO_START, 0, 3, starts, set.start);
    r.y += 6;
    text_lines(c, F_SMALL + t->fonts, rect(r.x, r.y, r.w, end - r.y), 0, t->dim,
               "Retro Weather for ArcaOS and OS/2, version " VERSION ".\n"
               "Forecasts, air quality and place search: Open-Meteo.com (CC BY 4.0). "
               "Alerts: US National Weather Service.");
}

/* ----------------------------------------------------------------- window */

static Rect ticker_area(const Canvas *c)
{
    return rect(0, c->h - 26, c->w, 26);
}

static void ticker_text(char *out, size_t size)
{
    const Units *u = &set.units;
    char a[64], b[64], d[64], e[64];
    if (report == 0) {
        strcpy(out, "Retro Weather");
        return;
    }
    snprintf(out, size, "Currently in %s: %s and %s   \xE2\x80\xA2   Feels like %s   \xE2\x80\xA2"
             "   Wind %s   \xE2\x80\xA2   Humidity %s", report->place.name,
             temp_text(a, u, report->now.temp), sky_text(report->now.code),
             temp_text(b, u, report->now.feels), wind_text(d, u, report->now.wind),
             percent_text(e, report->now.humidity));
    /* "67 degrees and clear sky", not "Clear sky". */
    {
        char *w = strstr(out, sky_text(report->now.code));
        if (w)
            *w |= 32;
    }
    if (report->days > 1) {
        size_t n = strlen(out);
        snprintf(out + n, size - n, "   \xE2\x80\xA2   Tomorrow: %s, high %s, low %s",
                 sky_text(report->day[1].code), temp_text(a, u, report->day[1].high),
                 temp_text(b, u, report->day[1].low));
    }
    if (report->alerts) {
        size_t n = strlen(out);
        snprintf(out + n, size - n, "   \xE2\x80\xA2   %s in effect", report->alert[0].event);
    }
}

static void status_text(char *out)
{
    char a[32];
    if (busy_weather || want_weather)
        strcpy(out, "Loading the weather...");
    else if (problem[0])
        strcpy(out, problem);
    else if (report) {
        unsigned long min = (clock_ms - loaded_ms) / 60000;
        int n = sprintf(out, "Conditions of %s. Checked ",
                        clock_text(a, &report->now.at, set.h24));
        if (min == 0)
            strcpy(out + n, "just now.");
        else
            sprintf(out + n, "%lu %s ago.", min, min == 1 ? "minute" : "minutes");
    } else
        strcpy(out, "Choose a place to begin.");
}

static void draw_ticker(Canvas *c)
{
    const Theme *t = look();
    Rect r = ticker_area(c), old;
    char s[700];
    if (t->look == LOOK_WARP) {
        fill(c, r, t->bg_top);
        fill(c, rect(8, r.y + 3, r.w - 16, 1), 0x808080);
        fill(c, rect(8, r.y + 4, r.w - 16, 1), 0xFFFFFF);
        status_text(s);
        draw_text_in(c, t, F_TEXT, rect(12, r.y + 5, r.w - 24, r.h - 6), -1,
                     problem[0] && !busy_weather ? t->warn : t->text, s);
        return;
    }
    shade(c, r, 0x0A1747, 0x050C2A);
    fill(c, rect(0, r.y, r.w, 1), 0xF79A1E);
    if (problem[0] || busy_weather || report == 0) {
        status_text(s);
        draw_text_in(c, t, F_BOLD, rect(162, r.y + 1, r.w - 172, r.h - 1), -1,
                     problem[0] && !busy_weather ? t->warn : t->text, s);
    } else {
        int w;
        ticker_text(s, sizeof s);
        w = text_width(F_BOLD + t->fonts, s);
        if (ticker_x < -w)
            ticker_x = r.w - 150;
        old = clip_to(c, rect(150, r.y, r.w - 150, r.h));
        draw_text(c, t, F_BOLD, 150 + (int)ticker_x, r.y + 6, t->text, s);
        clip_back(c, old);
    }
    shade(c, rect(0, r.y + 1, 150, 13), 0xFFF0C0, 0xFFB93C);
    shade(c, rect(0, r.y + 14, 150, 12), 0xF79A1E, 0xD96A00);
    draw_text_in(c, t, F_BOLD, rect(0, r.y, 150, r.h), 0, t->head_text, "WEATHER UPDATE");
}

int ui_ticker(Canvas *c, Rect *r)
{
    unsigned long passed = clock_ms - ticker_ms;
    ticker_ms = clock_ms;
    if (look()->look != LOOK_CAST || report == 0 || problem[0] || busy_weather)
        return 0;
    /* The same speed however often this is called, without a jump after a
       pause. */
    ticker_x -= (passed > 200 ? 200 : passed) * 0.06;
    draw_ticker(c);
    *r = ticker_area(c);
    return 1;
}

static void top_bar(Canvas *c)
{
    const Theme *t = look();
    Rect f = rect(84, 8, c->w - 84 - 200, 25);
    char name[200];
    int x = f.x + 7, w = 0;
    Rect old;

    draw_text_in(c, t, F_BOLD, rect(12, 8, 72, 25), -1, t->text, "Location:");
    draw_field(c, t, f);
    spot(f, DO_FIELD, 0);
    old = clip_to(c, rect(f.x + 4, f.y, f.w - 8, f.h));
    if (typing || typed[0]) {
        char before[128];
        memcpy(before, typed, cursor);
        before[cursor] = 0;
        w = text_width(F_TEXT + t->fonts, before);
        /* Long text slides so that the cursor stays in view. */
        if (w > f.w - 16)
            x -= w - (f.w - 16);
        text(c, F_TEXT + t->fonts, x, f.y + 5, t->field_text, typed);
        if (typing)
            fill(c, rect(x + w, f.y + 5, 1, 15), t->field_text);
        if (typing && typed[0] == 0)
            text(c, F_TEXT + t->fonts, x + 5, f.y + 5, 0x808080, "City or postal code");
    } else if (here()) {
        place_text(name, sizeof name, here());
        text(c, F_TEXT + t->fonts, x, f.y + 5, t->field_text, name);
    } else {
        text(c, F_TEXT + t->fonts, x, f.y + 5, 0x808080, "City or postal code");
    }
    clip_back(c, old);
    button(c, rect(c->w - 192, 8, 70, 25), "Find", DO_SEARCH, 0, 0);
    button(c, rect(c->w - 114, 8, 102, 25), busy_weather ? "Loading..." : "Refresh", DO_REFRESH, 0,
           0);
}

static void tabs(Canvas *c, int x, int y, int room)
{
    const Theme *t = look();
    static const char *const names[PAGES] = { "Overview", "Hourly", "10 Days", "Alerts", "Places",
                                              "Settings" };
    char s[32];
    int i, w = room / PAGES - 4;
    if (w > 100)
        w = 100;
    for (i = 0; i < PAGES; i++) {
        Rect r = rect(x + i * (w + 4), y, w, 27);
        strcpy(s, names[i]);
        if (i == PAGE_ALERTS && report && report->alerts)
            sprintf(s, "Alerts (%d)", report->alerts);
        draw_tab(c, t, r, s, i, i == page_now ? B_ON : is_hot(DO_PAGE, i) ? B_HOT : B_NORMAL);
        spot(r, DO_PAGE, i);
    }
}

void ui_paint(Canvas *c)
{
    const Theme *t = look();
    int side = 228, x = 12, y = 44, bottom = c->h - 32;
    Rect page, in;

    changed = 0;
    spot_count = 0;
    scroll_max = 0;
    draw_background(c, t);
    top_bar(c);
    /* A narrow window has room for the side only next to the overview. */
    if (report && (c->w >= 780 || page_now == PAGE_OVERVIEW)) {
        Rect old = clip_to(c, rect(0, 0, c->w, bottom));
        sidebar(c, rect(x, y, side, bottom - y));
        clip_back(c, old);
        x += side + 14;
    }
    page = rect(x, y + 26, c->w - x - 12, bottom - y - 26);
    draw_page(c, t, page);
    tabs(c, x, y, page.w);
    if (t->look == LOOK_WARP && page_now < PAGES) {
        /* The open tab and the page are one sheet: no line between them. */
        int w = page.w / PAGES - 4;
        if (w > 100)
            w = 100;
        fill(c, rect(x + page_now * (w + 4) + 1, page.y, w - 3, 2), t->bg_top);
    }
    in = rect(page.x + 12, page.y + 12, page.w - 24, page.h - 24);
    if (page_now == PAGE_PLACES)
        places(c, in);
    else if (page_now == PAGE_SETTINGS)
        settings(c, in);
    else if (here() == 0)
        note(c, in, "Welcome", "Type a city or a postal code in the field at the top and press "
             "Enter to see its weather.");
    else if (report == 0)
        note(c, in, problem[0] ? "The weather could not be loaded" : "Loading the weather...",
             problem[0] ? problem : "This takes a few seconds.");
    else if (page_now == PAGE_OVERVIEW)
        overview(c, in);
    else if (page_now == PAGE_HOURLY)
        hourly(c, in);
    else if (page_now == PAGE_DAILY)
        daily(c, in);
    else
        alerts(c, in);
    draw_ticker(c);
}

/* ------------------------------------------------------------------ input */

static const Spot *spot_at(int x, int y)
{
    int i;
    for (i = spot_count - 1; i >= 0; i--) {
        Rect r = spots[i].r;
        if (x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h)
            return &spots[i];
    }
    return 0;
}

void ui_page(int page)
{
    if (page < 0 || page >= PAGES)
        return;
    if (page != page_now)
        scroll = 0;
    page_now = page;
    changed = 1;
}

void ui_find(void)
{
    typing = 1;
    typed[0] = 0;
    cursor = 0;
    ui_page(PAGE_PLACES);
}

static void act(int action, int arg)
{
    switch (action) {
    case DO_PAGE: ui_page(arg); break;
    case DO_REFRESH: ui_refresh(); break;
    case DO_FIELD: break;
    case DO_SEARCH: search(); break;
    case DO_FOUND: choose_found(arg); break;
    case DO_PLACE: go_to(arg); break;
    case DO_REMOVE: {
        int gone = arg == set.current;
        settings_remove(&set, arg);
        save();
        if (gone) {
            free_report(report);
            report = 0;
            problem[0] = 0;
            ui_refresh();
        }
        break;
    }
    case DO_ALERT:
        alert_pick = arg;
        scroll = 0;
        break;
    case DO_THEME: set.theme = arg; save(); break;
    case DO_UNIT:
        set.units.pick[arg / 10] = arg % 10;
        set.units_chosen = 1;
        save();
        break;
    case DO_CLOCK: set.h24 = arg; save(); break;
    case DO_EVERY: set.refresh = every_choice[arg]; save(); break;
    case DO_START: set.start = arg; save(); break;
    }
    changed = 1;
}

void ui_move(int x, int y)
{
    const Spot *s = spot_at(x, y);
    int action = s ? s->action : DO_NOTHING, arg = s ? s->arg : 0;
    if (action != hot_action || arg != hot_arg) {
        hot_action = action;
        hot_arg = arg;
        changed = 1;
    }
}

void ui_leave(void)
{
    if (hot_action != DO_NOTHING)
        changed = 1;
    hot_action = DO_NOTHING;
}

void ui_press(int x, int y)
{
    const Spot *s = spot_at(x, y);
    int was = typing;
    if (s && s->action == DO_SCROLLBAR) {
        dragging = 1;
        ui_drag(x, y);
        return;
    }
    typing = s && (s->action == DO_FIELD || s->action == DO_SEARCH);
    if (typing != was) {
        changed = 1;
        if (typing && s->action == DO_FIELD) {
            typed[0] = 0;
            cursor = 0;
        }
    }
    if (s)
        act(s->action, s->arg);
}

void ui_drag(int x, int y)
{
    int to;
    (void)x;
    if (!dragging || scroll_bar.h < 1)
        return;
    to = (int)((double)(y - scroll_bar.y) / scroll_bar.h * (scroll_max + 1));
    to = to < 0 ? 0 : to > scroll_max ? scroll_max : to;
    if (to != scroll) {
        scroll = to;
        changed = 1;
    }
}

void ui_release(void)
{
    dragging = 0;
}

void ui_scroll(int lines)
{
    int to = scroll + lines;
    to = to < 0 ? 0 : to > scroll_max ? scroll_max : to;
    if (to != scroll) {
        scroll = to;
        changed = 1;
    }
}

void ui_key(int key)
{
    int choosing = page_now == PAGE_PLACES && found_count > 0;
    changed = 1;
    if (typing) {
        int n = (int)strlen(typed), from = cursor;
        switch (key) {
        case KEY_LEFT:
            while (cursor > 0 && ((unsigned char)typed[--cursor] & 0xC0) == 0x80)
                ;
            return;
        case KEY_RIGHT:
            if (cursor < n)
                do
                    cursor++;
                while (((unsigned char)typed[cursor] & 0xC0) == 0x80);
            return;
        case KEY_HOME: cursor = 0; return;
        case KEY_END: cursor = n; return;
        case KEY_BACKSPACE:
            while (cursor > 0 && ((unsigned char)typed[--cursor] & 0xC0) == 0x80)
                ;
            memmove(typed + cursor, typed + from, n - from + 1);
            found_count = 0;
            return;
        case KEY_DELETE:
            if (cursor < n) {
                do
                    from++;
                while (((unsigned char)typed[from] & 0xC0) == 0x80);
                memmove(typed + cursor, typed + from, n - from + 1);
                found_count = 0;
            }
            return;
        case KEY_ESCAPE:
            typing = 0;
            typed[0] = 0;
            cursor = 0;
            found_count = 0;
            return;
        case KEY_TAB:
            typing = 0;
            return;
        }
    }
    if (choosing && key == KEY_UP) {
        if (found_pick > 0)
            found_pick--;
        return;
    }
    if (choosing && key == KEY_DOWN) {
        if (found_pick < found_count - 1)
            found_pick++;
        return;
    }
    switch (key) {
    case KEY_ENTER:
        if (choosing)
            choose_found(found_pick);
        else if (typing && !busy_search)
            search();
        break;
    case KEY_TAB: typing = 1; break;
    case KEY_LEFT: ui_page((page_now + PAGES - 1) % PAGES); break;
    case KEY_RIGHT: ui_page((page_now + 1) % PAGES); break;
    case KEY_UP: ui_scroll(-1); break;
    case KEY_DOWN: ui_scroll(1); break;
    case KEY_PAGEUP: ui_scroll(-scroll_page); break;
    case KEY_PAGEDOWN: ui_scroll(scroll_page); break;
    case KEY_HOME: ui_scroll(-scroll_max); break;
    case KEY_END: ui_scroll(scroll_max); break;
    }
}

void ui_type(const char *utf8)
{
    size_t n = strlen(utf8), have;
    if (!typing) {
        /* Typing anywhere starts a search. */
        typing = 1;
        typed[0] = 0;
        cursor = 0;
    }
    have = strlen(typed);
    if (have + n >= sizeof typed)
        return;
    memmove(typed + cursor + n, typed + cursor, have - cursor + 1);
    memcpy(typed + cursor, utf8, n);
    cursor += (int)n;
    found_count = 0;
    changed = 1;
}

/* weather.exe: the forecast in a text window. */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include "data.h"
#include "system.h"
#include "version.h"

/* Prints UTF-8 text in code page 850, which OS/2 text windows use. 437 has
   the same degree sign. Letters it lacks lose their accent or become '?'. */
static void put(const char *s)
{
    static const unsigned char latin1[96] = {
        0xFF, 0xAD, 0xBD, 0x9C, 0xCF, 0xBE, 0xDD, 0xF5, 0xF9, 0xB8, 0xA6, 0xAE, 0xAA, 0xF0, 0xA9, 0xEE,
        0xF8, 0xF1, 0xFD, 0xFC, 0xEF, 0xE6, 0xF4, 0xFA, 0xF7, 0xFB, 0xA7, 0xAF, 0xAC, 0xAB, 0xF3, 0xA8,
        0xB7, 0xB5, 0xB6, 0xC7, 0x8E, 0x8F, 0x92, 0x80, 0xD4, 0x90, 0xD2, 0xD3, 0xDE, 0xD6, 0xD7, 0xD8,
        0xD1, 0xA5, 0xE3, 0xE0, 0xE2, 0xE5, 0x99, 0x9E, 0x9D, 0xEB, 0xE9, 0xEA, 0x9A, 0xED, 0xE8, 0xE1,
        0x85, 0xA0, 0x83, 0xC6, 0x84, 0x86, 0x91, 0x87, 0x8A, 0x82, 0x88, 0x89, 0x8D, 0xA1, 0x8C, 0x8B,
        0xD0, 0xA4, 0x95, 0xA2, 0x93, 0xE4, 0x94, 0xF6, 0x9B, 0x97, 0xA3, 0x96, 0x81, 0xEC, 0xE7, 0x98 };
    static const char extended[] =              /* U+0100 to U+017F without accents */
        "AaAaAaCcCcCcCcDdDdEeEeEeEeEeGgGgGgGgHhHhIiIiIiIiIiIiJjKkkLlLlLlLlLlNnNnNnnNnOoOoOoOoRrRrRrSs"
        "SsSsSsTtTtTtUuUuUuUuUuUuWwYyYZzZzZzs";
    while (*s) {
        unsigned long c = next_letter(&s);
        if (c == 0x2013 || c == 0x2014)
            c = '-';
        else if (c == 0x2018 || c == 0x2019)
            c = '\'';
        else if (c == 0x201C || c == 0x201D)
            c = '"';
#ifdef __OS2__
        if (c >= 0xA0 && c <= 0xFF)
            c = latin1[c - 0xA0];
        else if (c >= 0x100 && c < 0x100 + sizeof extended - 1)
            c = (unsigned char)extended[c - 0x100];
        else if (c > 0x7F)
            c = '?';
        putchar((int)c);
#else
        (void)latin1;
        if (c < 0x80)
            putchar((int)c);
        else if (c < 0x100)
            putchar(0xC0 | (int)(c >> 6)), putchar(0x80 | (int)(c & 63));
        else
            putchar(c < 0x100 + sizeof extended - 1 ? extended[c - 0x100] : '?');
#endif
    }
}

/* Long text, broken between words to fit a window of 80 letters. */
static void put_wrapped(const char *s)
{
    char word[200];
    int at = 0;
    while (*s) {
        const char *p = s;
        int n = 0, bytes = 0;
        while (*p && *p != ' ' && *p != '\n' && p - s < (int)sizeof word - 5) {
            next_letter(&p);
            n++;
        }
        bytes = (int)(p - s);
        memcpy(word, s, bytes);
        word[bytes] = 0;
        if (at > 0 && at + 1 + n > 76) {
            putchar('\n');
            at = 0;
        }
        printf(at ? " " : "  ");
        put(word);
        at += n + 1;
        s = p;
        if (*s == ' ')
            s++;
        else if (*s == '\n') {
            putchar('\n');
            at = 0;
            while (*++s == '\n')
                putchar('\n');
        }
    }
    putchar('\n');
}

/* A column of the given width, padded on the right. */
static void cell(const char *s, int width)
{
    const char *p = s;
    int n = 0;
    while (*p) {
        next_letter(&p);
        n++;
    }
    put(s);
    for (; n < width; n++)
        putchar(' ');
}

static void row(const char *label, const char *value)
{
    printf("  ");
    cell(label, 14);
    put(value);
    putchar('\n');
}

static void help(void)
{
    printf("Retro Weather for ArcaOS and OS/2, version " VERSION "\n\n"
           "  weather [place] [options]\n\n"
           "Without a place it shows the last one used. Examples:\n"
           "  weather Denver\n"
           "  weather \"Paris, Texas\"\n\n"
           "Options:\n"
           "  -h, --hourly      the next 24 hours\n"
           "  -a, --alerts      the full text of weather alerts (US)\n"
           "  -l, --list        list the places that match, without a forecast\n"
           "  -u, --units us    or metric\n"
           "  --help            this text\n\n"
           "Forecasts: Open-Meteo.com (CC BY 4.0). Alerts: US National Weather Service.\n");
}

static int same_word(const char *a, const char *b)
{
    for (; *a && *b; a++, b++) {
        int x = *a >= 'A' && *a <= 'Z' ? *a + 32 : *a, y = *b >= 'A' && *b <= 'Z' ? *b + 32 : *b;
        if (x != y)
            return 0;
    }
    return *a == *b;
}

/* "Paris, Texas": looks for Paris and prefers the one in Texas. */
static int find(char *text, Place *found, int *count, char *err, int errlen)
{
    char *comma = strchr(text, ',');
    int i;
    if (comma) {
        *comma++ = 0;
        while (*comma == ' ')
            comma++;
    }
    *count = find_places(text, found, MAX_FOUND, err, errlen);
    if (*count == 0)
        sprintf(err, "No place called \"%.80s\" was found.", text);
    if (*count <= 0)
        return -1;
    if (comma && *comma)
        for (i = 0; i < *count; i++)
            if (same_word(comma, found[i].region) || same_word(comma, found[i].country) ||
                same_word(comma, found[i].code))
                return i;
    return 0;
}

static void show(const Report *r, const Settings *s, int hourly, int alerts)
{
    const Units *u = &s->units;
    char a[80], b[80], line[300];
    const char *moon;
    double lit;
    int i, waxing;

    place_text(line, sizeof line, &r->place);
    putchar('\n');
    put(line);
    printf("   %s %d %s, %s\n\n", weekday_names[weekday(&r->now.at)], r->now.at.day,
           month_names[r->now.at.month - 1], clock_text(a, &r->now.at, s->h24));
    sprintf(line, "  %s%s  %s\n", temp_text(a, u, r->now.temp), u->pick[U_TEMP] ? "C" : "F",
            sky_text(r->now.code));
    put(line);
    putchar('\n');
    row("Feels like", temp_text(a, u, r->now.feels));
    sprintf(line, "%s / %s", temp_text(a, u, r->day[0].high), temp_text(b, u, r->day[0].low));
    row("High / low", line);
    sprintf(line, "%s %s", wind_text(a, u, r->now.wind), compass(r->now.wind_from));
    row("Wind", line);
    row("Gusts", wind_text(a, u, r->now.gust));
    row("Humidity", percent_text(a, r->now.humidity));
    row("Dew point", temp_text(a, u, r->dew));
    row("Pressure", pressure_text(a, u, r->pressure));
    row("Visibility", distance_text(a, u, r->visibility));
    row("Cloud cover", percent_text(a, r->cloud));
    if (HAS(r->now.uv)) {
        sprintf(line, "%.0f %s", r->now.uv, uv_word(r->now.uv));
        row("UV index", line);
    }
    if (HAS(r->aqi)) {
        sprintf(line, "%.0f %s", r->aqi, aqi_word(r->aqi, r->aqi_us));
        row("Air quality", line);
    }
    sprintf(line, "%s / %s", clock_text(a, &r->day[0].sunrise, s->h24),
            clock_text(b, &r->day[0].sunset, s->h24));
    row("Sunrise / set", line);
    moon = moon_word(r->unix_time, &lit, &waxing);
    sprintf(line, "%s, %.0f%%", moon, lit * 100);
    row("Moon", line);

    if (r->alerts) {
        printf("\n");
        for (i = 0; i < r->alerts; i++) {
            const Alert *al = &r->alert[i];
            printf("  !! ");
            put(al->event);
            if (al->until.year)
                printf(" until %s %s", weekday_names[weekday(&al->until)],
                       clock_text(a, &al->until, s->h24));
            putchar('\n');
            if (alerts) {
                putchar('\n');
                put_wrapped(al->text);
                putchar('\n');
            }
        }
        if (!alerts)
            printf("     (weather --alerts shows the full text)\n");
    } else if (r->alerts_error[0]) {
        printf("\n  Alerts could not be checked: %s\n", r->alerts_error);
    } else if (alerts) {
        printf(r->alerts_checked ? "\n  No active alerts.\n"
                                 : "\n  Alerts are only available for the United States.\n");
    }

    if (hourly) {
        printf("\n  Hour     Temp   Rain  Wind          Sky\n");
        for (i = r->first_hour; i < r->hours && i < r->first_hour + 24; i++) {
            const Hour *h = &r->hour[i];
            printf("  ");
            cell(hour_text(a, &h->at, s->h24), 9);
            cell(temp_text(a, u, h->temp), 7);
            cell(percent_text(a, h->rain_chance), 6);
            sprintf(line, "%s %s", wind_text(a, u, h->wind), compass(h->wind_from));
            cell(line, 14);
            printf("%s\n", sky_text(h->code));
        }
    }
    printf("\n  Day          High   Low    Rain  Amount    Sky\n");
    for (i = 0; i < r->days; i++) {
        const Day *d = &r->day[i];
        sprintf(line, "%s %d %s", weekday_names[weekday(&d->at)], d->at.day,
                month_names[d->at.month - 1]);
        printf("  ");
        cell(i ? line : "Today", 13);
        cell(temp_text(a, u, d->high), 7);
        cell(temp_text(a, u, d->low), 7);
        cell(percent_text(a, d->rain_chance), 6);
        cell(rain_text(a, u, d->rain_mm), 10);
        printf("%s\n", sky_text(d->code));
    }
    printf("\n");
}

int main(int argc, char **argv)
{
    static Settings s;
    static Place found[MAX_FOUND];
    char file[300], text[256] = "", err[256] = "";
    int i, hourly = 0, alerts = 0, list = 0, units = -1, count = 0;
    Report *r;

    program_file(file, sizeof file, SETTINGS_FILE);
    settings_load(&s, file);
    for (i = 1; i < argc; i++) {
        const char *a = argv[i];
        if (strcmp(a, "-h") == 0 || strcmp(a, "--hourly") == 0)
            hourly = 1;
        else if (strcmp(a, "-a") == 0 || strcmp(a, "--alerts") == 0)
            alerts = 1;
        else if (strcmp(a, "-l") == 0 || strcmp(a, "--list") == 0)
            list = 1;
        else if ((strcmp(a, "-u") == 0 || strcmp(a, "--units") == 0) && i + 1 < argc &&
                 (strcmp(argv[i + 1], "us") == 0 || strcmp(argv[i + 1], "metric") == 0))
            units = argv[++i][0] == 'u';
        else if (a[0] == '-') {
            help();
            return strcmp(a, "--help") == 0 ? 0 : 2;
        } else if (strlen(text) + strlen(a) + 2 < sizeof text) {
            /* Words without quotes belong together. */
            if (text[0])
                strcat(text, " ");
            strcat(text, a);
        }
    }
    if (text[0]) {
        char wide[512];
        to_utf8(wide, sizeof wide, text);
        i = find(wide, found, &count, err, sizeof err);
        if (i < 0) {
            fprintf(stderr, "%s\n", err);
            return 1;
        }
        if (list) {
            for (i = 0; i < count; i++) {
                char line[200];
                place_text(line, sizeof line, &found[i]);
                put(line);
                putchar('\n');
            }
            return 0;
        }
        if (!settings_choose(&s, &found[i])) {
            /* The list is full: use the place without keeping it. */
            s.place[MAX_PLACES - 1] = found[i];
            s.current = MAX_PLACES - 1;
        } else {
            settings_save(&s, file);
        }
    }
    if (s.current < 0) {
        help();
        return 2;
    }
    if (units >= 0)
        units_preset(&s.units, units);
    r = read_weather(&s.place[s.current], err, sizeof err);
    if (r == 0) {
        fprintf(stderr, "%s\n", err);
        return 1;
    }
    show(r, &s, hourly, alerts);
    free_report(r);
    return 0;
}

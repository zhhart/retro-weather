/* Checks of the parts that need no network: reading replies, units, words
   and the settings file. */
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include "../src/data.h"
#include "../src/json.h"
#include "../src/system.h"

static int failed, count;

static void same(const char *what, const char *got, const char *want)
{
    count++;
    if (strcmp(got, want) != 0) {
        printf("FAIL %s: got \"%s\", want \"%s\"\n", what, got, want);
        failed++;
    }
}

static void is(const char *what, int ok)
{
    count++;
    if (!ok) {
        printf("FAIL %s\n", what);
        failed++;
    }
}

static int valid(const char *text)
{
    char *t = malloc(strlen(text) + 1);
    Json *j = json_parse(strcpy(t, text));
    int ok = j != 0;
    json_free(j);
    free(t);
    return ok;
}

static void json(void)
{
    char t[] = "{\"a\":[1,-2.5e1,null,true],\"b\":\"\\u00e9\\n\\\"\\ud83d\\ude00\",\"c\":{}}";
    char deep[400];
    Json *j = json_parse(t);
    is("json parses", j != 0);
    is("json count", json_get(j, "a")->count == 4);
    is("json number", json_get(j, "a")->child->next->number == -25);
    same("json text", json_text(j, "b"), "\xC3\xA9\n\"\xF0\x9F\x98\x80");
    is("json missing", json_get(j, "zz") == 0 && json_number(j, "b", 7) == 7);
    json_free(j);
    is("json empty", !valid(""));
    is("json cut off", !valid("{\"a\":[1,2"));
    is("json cut text", !valid("\"abc"));
    is("json cut escape", !valid("\"abc\\"));
    is("json cut unicode", !valid("\"\\u12"));
    is("json trailing", !valid("{} x"));
    is("json comma", !valid("[1,]"));
    is("json html", !valid("<html></html>"));
    memset(deep, '[', 399);
    deep[399] = 0;
    is("json depth", !valid(deep));
}

static void units(void)
{
    char b[80];
    Units us, m;
    units_preset(&us, 1);
    units_preset(&m, 0);
    same("temp f", temp_text(b, &us, 0), "32\xC2\xB0");
    same("temp round", temp_text(b, &m, -0.4), "0\xC2\xB0");
    same("temp below", temp_text(b, &m, -2.5), "-3\xC2\xB0");
    same("temp none", temp_text(b, &m, MISSING), "--");
    same("wind", wind_text(b, &us, 16.09), "10 mph");
    m.pick[U_WIND] = 2;
    same("wind m/s", wind_text(b, &m, 9), "2.5 m/s");
    same("pressure", pressure_text(b, &us, 1013.25), "29.92 inHg");
    same("pressure hpa", pressure_text(b, &m, 1013.25), "1013 hPa");
    same("rain", rain_text(b, &us, 12.7), "0.50 in");
    same("snow", snow_text(b, &us, 5.08), "2.0 in");
    same("snow cm", snow_text(b, &m, 5.08), "5.1 cm");
    same("distance", distance_text(b, &us, 16093.44), "10.0 mi");
    is("imperial", uses_imperial("US") && !uses_imperial("CA") && !uses_imperial(""));
}

static void words(void)
{
    char b[80];
    When w;
    double lit;
    int waxing;
    Place p = { "Paris", "Texas", "United States", "US", 33.66, -95.55 };
    is("date", parse_when("2026-12-25T14:05", &w) && weekday(&w) == 5);
    same("clock", clock_text(b, &w, 0), "2:05pm");
    same("clock 24", clock_text(b, &w, 1), "14:05");
    same("hour", hour_text(b, &w, 0), "2pm");
    is("leap day", parse_when("2028-02-29", &w) && weekday(&w) == 2);
    same("midnight", clock_text(b, &w, 0), "12:00am");
    is("bad date", !parse_when("soon", &w) && !parse_when(0, &w) && !parse_when("2026-13-01", &w));
    same("no clock", clock_text(b, &w, 0), "--");
    same("compass", compass(359), "N");
    same("compass 2", compass(225), "SW");
    same("moon", moon_word(947182440.0, &lit, &waxing), "New moon");
    is("moon dark", lit < 0.001);
    same("full moon", moon_word(947182440.0 + 14.765 * 86400, &lit, &waxing), "Full moon");
    same("place", place_text(b, sizeof b, &p), "Paris, Texas");
    strcpy(p.region, "Paris");
    strcpy(p.country, "France");
    strcpy(p.code, "FR");
    same("place abroad", place_text(b, sizeof b, &p), "Paris, France");
    same("short", place_text(b, 8, &p), "Paris, ");
}

static void settings(const char *file)
{
    static Settings s, t;
    Place a = { "Denver", "Colorado", "United States", "US", 39.7392, -104.9847 };
    Place b = { "Z\xC3\xBCrich", "Zurich", "Switzerland", "CH", 47.3667, 8.55 };
    int i;
    FILE *f;
    settings_default(&s);
    is("no place", s.current == -1);
    settings_choose(&s, &b);
    is("metric abroad", s.units.pick[U_TEMP] == 1);
    settings_choose(&s, &a);
    settings_choose(&s, &a);
    is("no doubles", s.places == 2 && s.current == 1);
    s.units_chosen = 1;
    units_preset(&s.units, 1);
    s.units.pick[U_WIND] = 3;
    s.refresh = 30;
    s.theme = 1;
    is("save", settings_save(&s, file));
    is("load", settings_load(&t, file));
    is("same", t.places == 2 && t.current == 1 && t.refresh == 30 && t.theme == 1 &&
               memcmp(&s.units, &t.units, sizeof s.units) == 0);
    same("utf-8 name", t.place[0].name, b.name);
    is("spot", same_place(&t.place[1], &a));
    settings_remove(&t, 0);
    is("remove", t.places == 1 && t.current == 0);
    settings_remove(&t, 0);
    is("remove last", t.places == 0 && t.current == -1);
    for (i = 0; i < MAX_PLACES + 3; i++) {
        a.lat = i;
        is("fill", settings_choose(&t, &a) == (i < MAX_PLACES));
    }
    f = fopen(file, "w");
    fprintf(f, "junk\nplace=\nplace=x|||||\nplace=a|b\ncurrent=99\nrefresh=-5\nwidth=1\n=\n");
    fclose(f);
    is("bad file", settings_load(&t, file) && t.places == 0 && t.current == -1 &&
                   t.refresh == 0 && t.width == 640);
    remove(file);
    is("no file", !settings_load(&t, file) && t.refresh == 15);
}

static void replies(void)
{
    static Report r;
    Place p[3];
    char found[] = "{\"results\":[{\"name\":\"A|b\",\"latitude\":1,\"longitude\":2,"
                   "\"country_code\":\"US\"},{\"name\":\"no spot\"}]}";
    char empty[] = "{\"generationtime_ms\":0.5}";
    char alerts[] = "{\"features\":[{\"properties\":{\"event\":\"Wind Advisory\",\"ends\":null,"
                    "\"expires\":\"2026-12-25T18:00:00-07:00\",\"headline\":\"H\",\"description\":"
                    "\"* WHAT...West winds\\n40 mph.\\n\\n* WHERE...Here.\",\"instruction\":null}},"
                    "{\"properties\":{}}]}";
    char bad[] = "{\"current\":{},\"hourly\":{},\"daily\":{}}";
    char few[] = "{\"utc_offset_seconds\":-25200,\"current\":{\"time\":\"2026-12-25T01:15\","
                 "\"temperature_2m\":null},\"hourly\":{\"time\":[\"2026-12-25T00:00\","
                 "\"2026-12-25T01:00\"],\"temperature_2m\":[1]},\"daily\":{\"time\":[\"2026-12-25\"]}}";
    is("places", parse_places(found, p, 3) == 1);
    same("no bars", p[0].name, "A b");
    is("no places", parse_places(empty, p, 3) == 0);
    is("alerts", parse_alerts(alerts, &r) == 1);
    same("alert text", r.alert[0].text, "H\n\n* WHAT...West winds 40 mph.\n\n* WHERE...Here.");
    is("alert end", r.alert[0].until.hour == 18);
    is("bad forecast", parse_forecast(bad, &r) < 0);
    is("short forecast", parse_forecast(few, &r) > 0 && r.hours == 2 && r.first_hour == 1);
    is("gaps", !HAS(r.now.temp) && r.hour[0].temp == 1 && !HAS(r.hour[1].temp) &&
               !HAS(r.day[0].high));
    is("utc", r.unix_time == 1798186500.0);
}

static void letters(void)
{
    const char *s = "\xC3\xA9\xE2\x80\x99\xFFx\xC3";
    is("letter 1", next_letter(&s) == 0xE9);
    is("letter 2", next_letter(&s) == 0x2019);
    is("bad letter", next_letter(&s) == '?');
    is("after it", next_letter(&s) == 'x');
    is("cut letter", next_letter(&s) == '?' && *s == 0);
}

int main(int argc, char **argv)
{
    json();
    units();
    words();
    settings(argc > 1 ? argv[1] : "test.ini");
    replies();
    letters();
    printf("%d checks, %d failed\n", count, failed);
    return failed != 0;
}

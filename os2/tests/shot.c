/* Runs the app without a window from a list of steps, and writes pictures.

    shot <settings file> <width> <height> step...

Steps: job (do the waiting work), tick:<ms>, page:<n>, click:<x>,<y>,
move:<x>,<y>, drag:<x>,<y>, scroll:<n>, key:<n>, type:<text>, size:<w>,<h>,
save:<file.ppm>, random:<seed> (thousands of random actions). */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include "../src/ui.h"

static Canvas c;

static void jobs(void)
{
    static Job j;
    while (ui_job(&j)) {
        job_run(&j);
        ui_done(&j);
    }
}

static void write_ppm(const char *name)
{
    FILE *f = fopen(name, "wb");
    int i;
    if (f == 0)
        exit(2);
    ui_paint(&c);
    fprintf(f, "P6 %d %d 255\n", c.w, c.h);
    for (i = 0; i < c.w * c.h; i++) {
        fputc(c.px[i] >> 16 & 255, f);
        fputc(c.px[i] >> 8 & 255, f);
        fputc(c.px[i] & 255, f);
    }
    fclose(f);
}

static void anything(unsigned seed)
{
    static const char *const letters[5] = { "a", "\xC3\xA9", " ", "Paris", "%" };
    unsigned long now = 0;
    int i;
    Rect r;
    srand(seed);
    for (i = 0; i < 3000; i++) {
        int x = rand() % c.w, y = rand() % c.h;
        switch (rand() % 12) {
        case 0: ui_press(x, y); ui_release(); break;
        case 1: ui_press(x, y); break;
        case 2: ui_drag(x, y); break;
        case 3: ui_move(x, y); break;
        case 4: ui_key(rand() % 14); break;
        case 5: ui_type(letters[rand() % 5]); break;
        case 6: ui_scroll(rand() % 21 - 10); break;
        case 7: ui_page(rand() % 8 - 1); break;
        case 8: now += rand() * 37UL % 900000; ui_tick(now); ui_ticker(&c, &r); break;
        case 9: ui_release(); ui_leave(); break;
        case 10: if (i % 10 == 0) jobs(); break;
        case 11: if (rand() % 6 == 0) canvas_size(&c, 1 + rand() % 1700, 1 + rand() % 1000); break;
        }
        if (ui_changed() || i % 50 == 0)
            ui_paint(&c);
    }
}

int main(int argc, char **argv)
{
    int i, x, y;
    if (argc < 4 || !canvas_size(&c, atoi(argv[2]), atoi(argv[3])))
        return 2;
    ui_start(argv[1]);
    ui_paint(&c);
    for (i = 4; i < argc; i++) {
        const char *s = argv[i], *v = strchr(s, ':');
        Rect r;
        v = v ? v + 1 : "";
        x = atoi(v);
        y = strchr(v, ',') ? atoi(strchr(v, ',') + 1) : 0;
        if (strcmp(s, "job") == 0) jobs();
        else if (strncmp(s, "tick", 4) == 0) { ui_tick(strtoul(v, 0, 10)); ui_ticker(&c, &r); }
        else if (strncmp(s, "page", 4) == 0) ui_page(x);
        else if (strncmp(s, "click", 5) == 0) { ui_move(x, y); ui_press(x, y); ui_release(); }
        else if (strncmp(s, "move", 4) == 0) ui_move(x, y);
        else if (strncmp(s, "drag", 4) == 0) { ui_press(x, y); ui_drag(x, y); }
        else if (strncmp(s, "scroll", 6) == 0) ui_scroll(x);
        else if (strncmp(s, "key", 3) == 0) ui_key(x);
        else if (strncmp(s, "type", 4) == 0) ui_type(v);
        else if (strncmp(s, "size", 4) == 0) canvas_size(&c, x, y);
        else if (strncmp(s, "save", 4) == 0) write_ppm(v);
        else if (strncmp(s, "random", 6) == 0) anything((unsigned)x);
        else return 2;
        ui_paint(&c);
    }
    ui_stop(c.w, c.h);
    free(c.px);
    return 0;
}

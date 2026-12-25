/* Weather pictures, drawn from circles and lines in any size. */
#include <math.h>
#include "theme.h"

typedef struct {
    Canvas *c;
    double x, y, s;         /* where it is, and one hundredth of its size */
    Color edge;
} Pen;

static double cloud_shape(double x, double y, const double *how)
{
    static const double puff[4][3] = { { 24, 62, 15 }, { 43, 47, 20 }, { 64, 54, 16 },
                                       { 78, 64, 12 } };
    double px = (x - how[0]) / how[2], py = (y - how[1]) / how[2], best = 1e9, dx, dy, d;
    int i;
    for (i = 0; i < 4; i++) {
        dx = px - puff[i][0];
        dy = py - puff[i][1];
        d = sqrt(dx * dx + dy * dy) - puff[i][2];
        if (d < best)
            best = d;
    }
    /* The flat bottom: a bar with round ends from the first puff to the last. */
    dx = px < 24 ? px - 24 : px > 79 ? px - 79 : 0;
    dy = py - 66;
    d = sqrt(dx * dx + dy * dy) - 11;
    return (d < best ? d : best) * how[2];
}

static void cloud(const Pen *p, double x, double y, double size, Color top, Color bottom)
{
    double how[3], s = p->s * size / 100;
    Rect box;
    how[0] = p->x + x * p->s;
    how[1] = p->y + y * p->s;
    how[2] = s;
    box = rect((int)(how[0] + 5 * s) - 1, (int)(how[1] + 23 * s) - 1, (int)(90 * s) + 4,
               (int)(58 * s) + 4);
    shape(p->c, box, cloud_shape, how, p->edge, p->edge, p->s * 2.4);
    shape(p->c, box, cloud_shape, how, top, bottom, 0);
}

static void sun(const Pen *p, double x, double y, double r)
{
    double cx = p->x + x * p->s, cy = p->y + y * p->s, s = p->s;
    int pass, i;
    for (pass = 0; pass < 2; pass++)
        for (i = 0; i < 12; i++) {
            double a = i * 3.14159265 / 6, len = r * (i & 1 ? 1.45 : 1.7);
            line(p->c, cx + cos(a) * r * s, cy + sin(a) * r * s, cx + cos(a) * len * s,
                 cy + sin(a) * len * s, (pass ? 0.22 : 0.22 * 1.9) * r * s,
                 pass ? 0xFFC428 : p->edge);
        }
    disc(p->c, cx, cy, (r + 2.4) * s, p->edge);
    disc(p->c, cx, cy, r * s, 0xF9A810);
    disc(p->c, cx, cy, r * 0.86 * s, 0xFFCB38);
    disc(p->c, cx - r * 0.22 * s, cy - r * 0.25 * s, r * 0.42 * s, 0xFFE58A);
}

typedef struct {
    double x, y, r, k, side;
} Moon;

/* The lit part: right of the edge between light and dark, which is half an
   ellipse k wide. */
static double moon_shape(double x, double y, const double *how)
{
    const Moon *m = (const Moon *)how;
    double dx = (x - m->x) * m->side, dy = y - m->y;
    double out = sqrt(dx * dx + dy * dy) - m->r;
    double half = m->r * m->r - dy * dy;
    double cut = (half > 0 ? sqrt(half) : 0) * m->k - dx;
    return out > cut ? out : cut;
}

void draw_moon(Canvas *c, double x, double y, double radius, double lit, int waxing)
{
    Moon m;
    m.x = x;
    m.y = y;
    m.r = radius;
    m.k = 1 - 2 * lit;
    m.side = waxing ? 1 : -1;
    disc(c, x, y, radius + 1, 0x303850);
    shape(c, rect((int)(x - radius) - 2, (int)(y - radius) - 2, (int)(2 * radius) + 4,
                  (int)(2 * radius) + 4), moon_shape, (const double *)&m, 0xFFFBE0, 0xF0E4A8, 0);
}

static void night(const Pen *p, double x, double y, double r)
{
    Moon m;
    int pass;
    for (pass = 0; pass < 2; pass++) {
        double more = pass ? 0 : p->s * 2.4;
        m.x = p->x + x * p->s;
        m.y = p->y + y * p->s;
        m.r = r * p->s;
        m.k = 0.25;
        m.side = -1;
        shape(p->c, rect((int)(m.x - m.r) - 3, (int)(m.y - m.r) - 3, (int)(2 * m.r) + 7,
                         (int)(2 * m.r) + 7), moon_shape, (const double *)&m,
              pass ? 0xFFF6C8 : p->edge, pass ? 0xE8CF70 : p->edge, more);
    }
}

static void drop(const Pen *p, double x, double y, double len, Color color)
{
    double x0 = p->x + x * p->s, y0 = p->y + y * p->s;
    line(p->c, x0, y0, x0 - len * 0.35 * p->s, y0 + len * p->s, 6.5 * p->s, p->edge);
    line(p->c, x0, y0, x0 - len * 0.35 * p->s, y0 + len * p->s, 3.8 * p->s, color);
}

static void flake(const Pen *p, double x, double y, double r)
{
    double cx = p->x + x * p->s, cy = p->y + y * p->s;
    int pass, i;
    for (pass = 0; pass < 2; pass++)
        for (i = 0; i < 3; i++) {
            double a = i * 3.14159265 / 3 + 0.52, dx = cos(a) * r * p->s, dy = sin(a) * r * p->s;
            line(p->c, cx - dx, cy - dy, cx + dx, cy + dy, (pass ? 2.6 : 5.6) * p->s,
                 pass ? 0xFFFFFF : p->edge);
        }
}

static void bolt(const Pen *p)
{
    static const double at[4][2] = { { 53, 62 }, { 42, 78 }, { 53, 78 }, { 43, 95 } };
    int pass, i;
    for (pass = 0; pass < 2; pass++)
        for (i = 0; i < 3; i++)
            line(p->c, p->x + at[i][0] * p->s, p->y + at[i][1] * p->s, p->x + at[i + 1][0] * p->s,
                 p->y + at[i + 1][1] * p->s, (pass ? 5 : 10) * p->s, pass ? 0xFFDC30 : p->edge);
}

void draw_sky(Canvas *c, const Theme *t, int x, int y, int size, int code, int is_day)
{
    Pen p;
    int i, storm = code >= 95, snow = (code >= 71 && code <= 77) || code == 85 || code == 86;
    int ice = code == 56 || code == 57 || code == 66 || code == 67;
    int heavy = code == 65 || code == 82 || code == 75 || code == 55 || code == 86;
    Color top = 0xFFFFFF, bottom = 0xC4D0E4, rain = 0x3C8CF0;

    p.c = c;
    p.x = x;
    p.y = y;
    p.s = size / 100.0;
    p.edge = t->look == LOOK_WARP ? 0x303030 : 0x0C1A48;
    if (code < 0) {
        draw_text_in(c, t, F_HEAD, rect(x, y, size, size), 0, t->dim, "?");
        return;
    }
    if (code <= 1 && (code == 0 || !is_day)) {
        if (is_day)
            sun(&p, 50, 50, 26);
        else
            night(&p, 50, 50, 32);
        return;
    }
    if (code == 1 || code == 2) {
        if (is_day)
            sun(&p, code == 1 ? 44 : 35, code == 1 ? 42 : 36, code == 1 ? 23 : 19);
        else
            night(&p, 34, 34, 23);
        if (code == 1)
            cloud(&p, 38, 38, 60, top, bottom);
        else
            cloud(&p, 14, 14, 86, top, bottom);
        return;
    }
    if (code == 3) {
        cloud(&p, 30, 0, 66, 0xC8D0DC, 0x9AA6B8);
        cloud(&p, 0, 12, 90, top, bottom);
        return;
    }
    if (code == 45 || code == 48) {
        cloud(&p, 6, -10, 88, 0xE4E8F0, 0xB4BECE);
        for (i = 0; i < 3; i++) {
            double ly = p.y + (68 + i * 11) * p.s, in = (i == 1 ? 10 : 18) * p.s;
            line(c, p.x + in, ly, p.x + 100 * p.s - in, ly, 8 * p.s, p.edge);
            line(c, p.x + in, ly, p.x + 100 * p.s - in, ly, 4.6 * p.s, 0xE8ECF4);
        }
        return;
    }
    if (storm || heavy) {
        top = 0xB8C0D0;
        bottom = 0x7C889C;
    } else {
        top = 0xE8ECF4;
        bottom = 0xAAB6CA;
    }
    if (snow) {
        for (i = 0; i < (heavy ? 4 : 3); i++)
            flake(&p, (heavy ? 20 : 25) + i * (heavy ? 20 : 25), i & 1 ? 89 : 78, 8);
    } else {
        for (i = 0; i < (heavy ? 5 : code == 51 || code == 61 || code == 80 ? 3 : 4); i++)
            if (!storm || i != 1)
                drop(&p, 28 + i * (heavy ? 14 : 18), 66 + (i & 1) * 5, 18, rain);
        if (ice)
            flake(&p, 82, 86, 8);
    }
    /* Showers have the sun or moon behind the cloud. */
    if (code >= 80 && code <= 86 && !heavy) {
        if (is_day)
            sun(&p, 32, 26, 16);
        else
            night(&p, 32, 24, 18);
    }
    cloud(&p, 5, -13, 90, top, bottom);
    if (storm)
        bolt(&p);
}

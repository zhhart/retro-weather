#include <math.h>
#include <stdlib.h>
#include <string.h>
#include "canvas.h"
#include "system.h"

Rect rect(int x, int y, int w, int h)
{
    Rect r;
    r.x = x;
    r.y = y;
    r.w = w;
    r.h = h;
    return r;
}

static Rect overlap(Rect a, Rect b)
{
    int x0 = a.x > b.x ? a.x : b.x, y0 = a.y > b.y ? a.y : b.y;
    int x1 = a.x + a.w < b.x + b.w ? a.x + a.w : b.x + b.w;
    int y1 = a.y + a.h < b.y + b.h ? a.y + a.h : b.y + b.h;
    return rect(x0, y0, x1 > x0 ? x1 - x0 : 0, y1 > y0 ? y1 - y0 : 0);
}

int canvas_size(Canvas *c, int w, int h)
{
    Color *px;
    if (w < 1)
        w = 1;
    if (h < 1)
        h = 1;
    if (w > 16000 || h > 16000)
        return 0;
    if (c->px == 0 || w != c->w || h != c->h) {
        px = malloc((size_t)w * h * sizeof *px);
        if (px == 0)
            return 0;
        free(c->px);
        c->px = px;
        c->w = w;
        c->h = h;
    }
    c->clip = rect(0, 0, w, h);
    return 1;
}

Rect clip_to(Canvas *c, Rect r)
{
    Rect old = c->clip;
    c->clip = overlap(old, r);
    return old;
}

void clip_back(Canvas *c, Rect old)
{
    c->clip = old;
}

/* t is 0 to 256. */
static Color blend(Color a, Color b, int t)
{
    unsigned rb = ((a & 0xFF00FF) * (256 - t) + (b & 0xFF00FF) * t) >> 8 & 0xFF00FF;
    unsigned g = ((a & 0x00FF00) * (256 - t) + (b & 0x00FF00) * t) >> 8 & 0x00FF00;
    return rb | g;
}

Color mix(Color a, Color b, double t)
{
    return blend(a, b, t <= 0 ? 0 : t >= 1 ? 256 : (int)(t * 256));
}

void fill(Canvas *c, Rect r, Color color)
{
    int x, y;
    r = overlap(r, c->clip);
    for (y = r.y; y < r.y + r.h; y++) {
        Color *p = c->px + (size_t)y * c->w;
        for (x = r.x; x < r.x + r.w; x++)
            p[x] = color;
    }
}

void shade(Canvas *c, Rect r, Color top, Color bottom)
{
    int y;
    for (y = 0; y < r.h; y++)
        fill(c, rect(r.x, r.y + y, r.w, 1),
             blend(top, bottom, r.h > 1 ? y * 256 / (r.h - 1) : 0));
}

void round_shade(Canvas *c, Rect r, int radius, int corners, Color top, Color bottom,
                 double alpha)
{
    Rect in = overlap(r, c->clip);
    int x, y;
    for (y = in.y; y < in.y + in.h; y++) {
        Color color = blend(top, bottom, r.h > 1 ? (y - r.y) * 256 / (r.h - 1) : 0);
        Color *p = c->px + (size_t)y * c->w;
        int up = y - r.y < radius, down = r.y + r.h - 1 - y < radius;
        for (x = in.x; x < in.x + in.w; x++) {
            double a = alpha;
            int left = x - r.x < radius, right = r.x + r.w - 1 - x < radius;
            if ((up && left && (corners & 1)) || (up && right && (corners & 2)) ||
                (down && right && (corners & 4)) || (down && left && (corners & 8))) {
                double dx = left ? r.x + radius - x - 0.5 : x + 0.5 - (r.x + r.w - radius);
                double dy = up ? r.y + radius - y - 0.5 : y + 0.5 - (r.y + r.h - radius);
                double d = radius - sqrt(dx * dx + dy * dy) + 0.5;
                if (d <= 0)
                    continue;
                if (d < 1)
                    a *= d;
            }
            p[x] = a >= 1 ? color : blend(p[x], color, (int)(a * 256));
        }
    }
}

void shape(Canvas *c, Rect box, Shape f, const double *how, Color top, Color bottom,
           double grow)
{
    Rect r = overlap(box, c->clip);
    int x, y;
    for (y = r.y; y < r.y + r.h; y++) {
        Color color = blend(top, bottom, box.h > 1 ? (y - box.y) * 256 / (box.h - 1) : 0);
        Color *p = c->px + (size_t)y * c->w;
        for (x = r.x; x < r.x + r.w; x++) {
            double a = 0.5 + grow - f(x + 0.5, y + 0.5, how);
            if (a >= 1)
                p[x] = color;
            else if (a > 0)
                p[x] = blend(p[x], color, (int)(a * 256));
        }
    }
}

static double from_line(double x, double y, const double *how)
{
    double dx = how[2] - how[0], dy = how[3] - how[1], len = dx * dx + dy * dy;
    double t = len > 0 ? ((x - how[0]) * dx + (y - how[1]) * dy) / len : 0;
    t = t < 0 ? 0 : t > 1 ? 1 : t;
    dx = x - how[0] - t * dx;
    dy = y - how[1] - t * dy;
    return sqrt(dx * dx + dy * dy) - how[4];
}

static double from_ring(double x, double y, const double *how)
{
    double d = sqrt((x - how[0]) * (x - how[0]) + (y - how[1]) * (y - how[1])) - how[2];
    return how[3] > 0 ? fabs(d) - how[3] / 2 : d;
}

static Rect around(double x0, double y0, double x1, double y1, double more)
{
    double l = x0 < x1 ? x0 : x1, t = y0 < y1 ? y0 : y1;
    int x = (int)floor(l - more), y = (int)floor(t - more);
    return rect(x, y, (int)ceil(fabs(x1 - x0) + 2 * more) + 2,
                (int)ceil(fabs(y1 - y0) + 2 * more) + 2);
}

void line(Canvas *c, double x0, double y0, double x1, double y1, double width, Color color)
{
    double how[5];
    how[0] = x0;
    how[1] = y0;
    how[2] = x1;
    how[3] = y1;
    how[4] = width / 2;
    shape(c, around(x0, y0, x1, y1, width / 2 + 1), from_line, how, color, color, 0);
}

void ring(Canvas *c, double x, double y, double radius, double width, Color color)
{
    double how[4];
    how[0] = x;
    how[1] = y;
    how[2] = radius;
    how[3] = width;
    shape(c, around(x, y, x, y, radius + width + 1), from_ring, how, color, color, 0);
}

void disc(Canvas *c, double x, double y, double radius, Color color)
{
    ring(c, x, y, radius, 0, color);
}

/* ------------------------------------------------------------------- text */

static const Glyph *glyph(const Font *f, unsigned long code)
{
    int lo = 0, hi = f->count - 1;
    while (lo <= hi) {
        int mid = (lo + hi) / 2;
        if (f->glyph[mid].code == code)
            return &f->glyph[mid];
        if (f->glyph[mid].code < code)
            lo = mid + 1;
        else
            hi = mid - 1;
    }
    return code == '?' || code == '-' ? 0 : glyph(f, '?');
}

int text(Canvas *c, int font, int x, int y, Color color, const char *s)
{
    const Font *f = &fonts[font];
    while (*s) {
        const Glyph *g = glyph(f, next_letter(&s));
        const unsigned char *bits;
        int i, j, wide;
        if (g == 0)
            continue;
        bits = font_bits + g->start;
        wide = (g->w + 1) / 2;
        for (j = 0; j < g->h; j++) {
            int py = y + g->y + j;
            Color *p;
            if (py < c->clip.y || py >= c->clip.y + c->clip.h)
                continue;
            p = c->px + (size_t)py * c->w;
            for (i = 0; i < g->w; i++) {
                int px = x + g->x + i, v = bits[j * wide + i / 2];
                v = i & 1 ? v & 15 : v >> 4;
                if (v && px >= c->clip.x && px < c->clip.x + c->clip.w)
                    p[px] = v == 15 ? color : blend(p[px], color, v * 17);
            }
        }
        x += g->advance;
    }
    return x;
}

int text_width(int font, const char *s)
{
    int w = 0;
    while (*s) {
        const Glyph *g = glyph(&fonts[font], next_letter(&s));
        w += g ? g->advance : 0;
    }
    return w;
}

int text_height(int font)
{
    return fonts[font].height;
}

void text_in(Canvas *c, int font, Rect r, int align, Color color, const char *s)
{
    char cut[300];
    int w = text_width(font, s), y = r.y + (r.h - text_height(font)) / 2;
    if (w > r.w) {
        size_t n = strlen(s);
        if (n > sizeof cut - 4)
            n = sizeof cut - 4;
        memcpy(cut, s, n);
        do {
            while (n > 0 && ((unsigned char)s[n] & 0xC0) == 0x80)
                n--;
            strcpy(cut + n, "\xE2\x80\xA6");
        } while (text_width(font, cut) > r.w && n-- > 0);
        s = cut;
        w = text_width(font, s);
        align = -1;
    }
    text(c, font, align < 0 ? r.x : align > 0 ? r.x + r.w - w : r.x + (r.w - w) / 2, y, color, s);
}

int text_lines(Canvas *c, int font, Rect r, int from, Color color, const char *s)
{
    const Font *f = &fonts[font];
    int n = 0, high = f->height + 2;
    Rect old;
    if (c)
        old = clip_to(c, r);
    while (*s) {
        const char *p = s, *end = s, *next = s;
        int w = 0;
        while (*p && *p != '\n') {
            const char *before = p;
            unsigned long code = next_letter(&p);
            const Glyph *g = glyph(f, code);
            if (code == ' ') {
                end = before;
                next = p;
            }
            w += g ? g->advance : 0;
            if (w > r.w && before > s) {
                if (end == s) {     /* one long word: cut it */
                    end = before;
                    next = before;
                }
                break;
            }
        }
        if (*p == 0 || *p == '\n') {
            if (w <= r.w || end == s) {
                end = p;
                next = *p ? p + 1 : p;
            }
        }
        if (c && n >= from && (n - from) * high < r.h) {
            char part[600];
            size_t len = end - s < (int)sizeof part - 1 ? (size_t)(end - s) : sizeof part - 1;
            memcpy(part, s, len);
            part[len] = 0;
            text(c, font, r.x, r.y + (n - from) * high, color, part);
        }
        n++;
        s = next;
    }
    if (c)
        clip_back(c, old);
    return n;
}

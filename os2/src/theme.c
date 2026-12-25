#include <string.h>
#include "theme.h"

const Theme themes[THEMES] = {
    { "OS/2 Warp style",
      "Gray sculpted panels and colored notebook tabs, like the OS/2 desktop of the late 1990s.",
      LOOK_WARP, 0,
      0xCCCCCC, 0xCCCCCC, 0xCCCCCC, 0xCCCCCC, 0x808080,
      0x000000, 0x404040, 0x000080, 0x005A8C, 0xA00000,
      0x000080, 0xFFFFFF, 0x000000,
      0xB03000, 0xE8C8A8 },
    { "Local Forecast 2000s",
      "Cable TV local forecasts of the 2000s: deep blue glass, gold headings and a news ticker.",
      LOOK_CAST, FONT_SIZES,
      0x0A1A55, 0x2E62CC, 0x2D5BC9, 0x122C78, 0x86A8F0,
      0xFFFFFF, 0xC4D4F8, 0xFFE45C, 0xA9D3FF, 0xFFB08A,
      0xFFFFFF, 0xFFFFFF, 0x101010,
      0xFFE45C, 0x3E6CD8 },
};

#define WHITE 0xFFFFFF
#define DARK 0x808080
#define FACE 0xCCCCCC

/* The two-tone edge of a raised part, or a sunken one with down set. */
static void bevel(Canvas *c, Rect r, int down)
{
    Color a = down ? DARK : WHITE, b = down ? WHITE : DARK;
    fill(c, rect(r.x, r.y, r.w, 1), a);
    fill(c, rect(r.x, r.y, 1, r.h), a);
    fill(c, rect(r.x, r.y + r.h - 1, r.w, 1), b);
    fill(c, rect(r.x + r.w - 1, r.y, 1, r.h), b);
}

static void frame(Canvas *c, Rect r, Color color)
{
    fill(c, rect(r.x, r.y, r.w, 1), color);
    fill(c, rect(r.x, r.y + r.h - 1, r.w, 1), color);
    fill(c, rect(r.x, r.y, 1, r.h), color);
    fill(c, rect(r.x + r.w - 1, r.y, 1, r.h), color);
}

static Rect inside(Rect r, int by)
{
    return rect(r.x + by, r.y + by, r.w - 2 * by, r.h - 2 * by);
}

/* A glass part with a thin bright border. */
static void glass(Canvas *c, Rect r, int radius, int corners, Color edge, Color top,
                  Color bottom)
{
    round_shade(c, r, radius, corners, edge, edge, 1);
    round_shade(c, inside(r, 1), radius - 1, corners, top, bottom, 1);
}

static void gold(Canvas *c, Rect r, int radius, int corners)
{
    int half = r.h / 2;
    round_shade(c, r, radius, corners, 0xF79A1E, 0xD96A00, 1);
    round_shade(c, rect(r.x, r.y, r.w, half), radius, corners & 3, 0xFFF0C0, 0xFFB93C, 1);
    fill(c, rect(r.x + radius, r.y + r.h - 1, r.w - 2 * radius, 1), 0x9A4A00);
}

void draw_text(Canvas *c, const Theme *t, int font, int x, int y, Color color, const char *s)
{
    if (t->look == LOOK_CAST && font != F_SMALL)
        text(c, font + t->fonts, x + 1, y + 1, 0x061038, s);
    text(c, font + t->fonts, x, y, color, s);
}

void draw_text_in(Canvas *c, const Theme *t, int font, Rect r, int align, Color color,
                  const char *s)
{
    if (t->look == LOOK_CAST && font != F_SMALL)
        text_in(c, font + t->fonts, rect(r.x + 1, r.y + 1, r.w, r.h), align, 0x061038, s);
    text_in(c, font + t->fonts, r, align, color, s);
}

void draw_background(Canvas *c, const Theme *t)
{
    if (t->look == LOOK_WARP) {
        fill(c, rect(0, 0, c->w, c->h), t->bg_top);
    } else {
        shade(c, rect(0, 0, c->w, c->h), t->bg_top, t->bg_bottom);
        shade(c, rect(0, 0, c->w, 40), 0x14296E, 0x0A1642);
    }
}

void draw_heading(Canvas *c, const Theme *t, Rect r, const char *title)
{
    if (t->look == LOOK_WARP) {
        int w = text_width(F_BOLD, title);
        draw_text_in(c, t, F_BOLD, r, -1, t->head_text, title);
        fill(c, rect(r.x + w + 8, r.y + r.h / 2, r.w - w - 8, 1), DARK);
        fill(c, rect(r.x + w + 8, r.y + r.h / 2 + 1, r.w - w - 8, 1), WHITE);
    } else {
        int w = text_width(F_BOLD + t->fonts, title) + 24;
        gold(c, rect(r.x, r.y, w, r.h), 5, 15);
        draw_text_in(c, t, F_BOLD, rect(r.x, r.y, w, r.h), 0, t->head_text, title);
    }
}

Rect draw_panel(Canvas *c, const Theme *t, Rect r, const char *title)
{
    if (t->look == LOOK_WARP) {
        /* The group box: an etched line with the title set into it. */
        Rect box = title ? rect(r.x, r.y + 7, r.w, r.h - 7) : r;
        frame(c, rect(box.x + 1, box.y + 1, box.w - 1, box.h - 1), WHITE);
        frame(c, rect(box.x, box.y, box.w - 1, box.h - 1), DARK);
        if (title) {
            fill(c, rect(r.x + 8, r.y, text_width(F_BOLD, title) + 8, 14), FACE);
            draw_text_in(c, t, F_BOLD, rect(r.x + 12, r.y - 1, r.w - 24, 16), -1, t->head_text,
                         title);
            return rect(r.x + 10, r.y + 18, r.w - 20, r.h - 26);
        }
        return inside(r, 8);
    }
    round_shade(c, rect(r.x + 3, r.y + 3, r.w, r.h), 7, 15, 0, 0, 0.3);
    glass(c, r, 7, 15, t->edge, t->panel_top, t->panel_bottom);
    if (title) {
        gold(c, rect(r.x + 1, r.y + 1, r.w - 2, 22), 6, 3);
        draw_text_in(c, t, F_BOLD, rect(r.x + 10, r.y + 1, r.w - 20, 22), -1, t->head_text,
                     title);
        return rect(r.x + 10, r.y + 28, r.w - 20, r.h - 34);
    }
    return inside(r, 9);
}

void draw_button(Canvas *c, const Theme *t, Rect r, const char *label, int state)
{
    Color ink = state == B_OFF ? (t->look == LOOK_WARP ? DARK : 0x9FB4E6) : t->text;
    if (t->look == LOOK_WARP) {
        frame(c, r, 0x404040);
        fill(c, inside(r, 1), state == B_ON ? 0xB8B8B8 : state == B_HOT ? 0xD8D8D8 : FACE);
        bevel(c, inside(r, 1), state == B_ON);
    } else if (state == B_ON) {
        round_shade(c, r, 5, 15, 0xFFF0C0, 0xFFF0C0, 1);
        gold(c, inside(r, 1), 4, 15);
    } else {
        glass(c, r, 5, 15, t->edge, state == B_HOT ? 0x7FA6F4 : 0x5F8AE4,
              state == B_HOT ? 0x3560C4 : 0x2348A0);
    }
    if (label)
        draw_text_in(c, t, state == B_ON || t->look == LOOK_CAST ? F_BOLD : F_TEXT,
                     rect(r.x + 4 + (state == B_ON && t->look == LOOK_WARP), r.y, r.w - 8, r.h),
                     0, ink, label);
}

void draw_tab(Canvas *c, const Theme *t, Rect r, const char *label, int index, int state)
{
    if (t->look == LOOK_WARP) {
        /* Each notebook tab has its own color; the open one is the page's. */
        static const Color colors[6] = { 0xFFE9A8, 0xBFE3C0, 0xC4D6F0, 0xF3C6C6, 0xE2CDEB,
                                         0xD9D3BD };
        Color face = state == B_ON ? FACE : colors[index % 6];
        int i;
        if (state == B_HOT)
            face = mix(face, WHITE, 0.4);
        if (state != B_ON) {
            r.y += 3;
            r.h -= 3;
        }
        for (i = 0; i < 5; i++) {       /* cut corners */
            fill(c, rect(r.x + 5 - i, r.y + i, r.w - 10 + 2 * i, 1), i ? face : WHITE);
            fill(c, rect(r.x + 5 - i, r.y + i, 1, 1), WHITE);
            fill(c, rect(r.x + r.w - 6 + i, r.y + i, 1, 1), 0x404040);
        }
        fill(c, rect(r.x + 1, r.y + 5, r.w - 2, r.h - 5), face);
        fill(c, rect(r.x, r.y + 5, 1, r.h - 5), WHITE);
        fill(c, rect(r.x + r.w - 1, r.y + 5, 1, r.h - 5), 0x404040);
        fill(c, rect(r.x + r.w - 2, r.y + 5, 1, r.h - 5), DARK);
    } else if (state == B_ON) {
        round_shade(c, r, 6, 3, 0xFFF0C0, 0xFFF0C0, 1);
        gold(c, rect(r.x + 1, r.y + 1, r.w - 2, r.h - 1), 5, 3);
    } else {
        glass(c, rect(r.x, r.y + 2, r.w, r.h - 2), 6, 3, t->edge,
              state == B_HOT ? 0x7FA6F4 : 0x5F8AE4, state == B_HOT ? 0x3560C4 : 0x2348A0);
    }
    draw_text_in(c, t, state == B_ON || t->look == LOOK_CAST ? F_BOLD : F_TEXT,
                 rect(r.x + 2, r.y + 1, r.w - 4, r.h), 0, t->text, label);
}

void draw_page(Canvas *c, const Theme *t, Rect r)
{
    if (t->look == LOOK_WARP) {
        fill(c, r, FACE);
        bevel(c, r, 0);
        fill(c, rect(r.x, r.y + r.h, r.w + 1, 1), 0x404040);
        fill(c, rect(r.x + r.w, r.y, 1, r.h), 0x404040);
    } else {
        round_shade(c, r, 7, 14, t->edge, t->edge, 1);
        round_shade(c, inside(r, 1), 6, 14, 0x0E2060, 0x2A5ABF, 1);
    }
}

void draw_field(Canvas *c, const Theme *t, Rect r)
{
    if (t->look == LOOK_WARP) {
        fill(c, r, t->field);
        bevel(c, r, 1);
        frame(c, inside(r, 1), 0x404040);
    } else {
        round_shade(c, r, 4, 15, 0xFFE45C, 0xFFE45C, 1);
        round_shade(c, inside(r, 1), 3, 15, 0xE8EEFF, t->field, 1);
    }
}

void draw_card(Canvas *c, const Theme *t, Rect r, int chosen)
{
    if (t->look == LOOK_WARP) {
        fill(c, r, chosen ? 0xFFF4C8 : 0xDDDDDD);
        bevel(c, r, 0);
    } else {
        glass(c, r, 6, 15, chosen ? 0xFFE45C : t->edge, t->panel_top, t->panel_bottom);
    }
}

void draw_row(Canvas *c, const Theme *t, Rect r, int chosen, int hot)
{
    if (t->look == LOOK_WARP) {
        if (chosen || hot)
            fill(c, r, chosen ? 0x99B4D8 : 0xDDDDDD);
    } else if (chosen || hot) {
        round_shade(c, r, 4, 15, chosen ? 0xF79A1E : 0x5F8AE4, chosen ? 0xD96A00 : 0x3560C4,
                    chosen ? 1 : 0.6);
    }
}

void draw_scrollbar(Canvas *c, const Theme *t, Rect r, int total, int shown, int at)
{
    int len, y;
    if (total <= shown || r.h < 1)
        return;
    len = r.h * shown / total;
    if (len < 24)
        len = 24;
    y = r.y + (r.h - len) * at / (total - shown);
    if (t->look == LOOK_WARP) {
        fill(c, r, 0xB0B0B0);
        bevel(c, r, 1);
        fill(c, rect(r.x + 1, y, r.w - 2, len), FACE);
        bevel(c, rect(r.x + 1, y, r.w - 2, len), 0);
    } else {
        round_shade(c, r, 4, 15, 0x0A1642, 0x0A1642, 0.7);
        glass(c, rect(r.x, y, r.w, len), 5, 15, t->edge, 0x7FA6F4, 0x3560C4);
    }
}

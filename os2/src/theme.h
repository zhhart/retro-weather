#ifndef THEME_H
#define THEME_H
#include "canvas.h"

typedef enum { LOOK_WARP, LOOK_CAST } Look;

typedef struct {
    const char *name, *about;
    Look look;
    int fonts;                          /* added to F_TEXT and the others */
    Color bg_top, bg_bottom;
    Color panel_top, panel_bottom, edge;
    Color text, dim, accent, cool, warn;
    Color head_text, field, field_text;
    Color graph, graph_fill;
} Theme;

#define THEMES 2
extern const Theme themes[THEMES];

void draw_background(Canvas *c, const Theme *t);
/* A panel, with a heading when title is not 0. Returns the space inside. */
Rect draw_panel(Canvas *c, const Theme *t, Rect r, const char *title);
void draw_heading(Canvas *c, const Theme *t, Rect r, const char *title);
enum { B_NORMAL, B_HOT, B_ON, B_OFF };
void draw_button(Canvas *c, const Theme *t, Rect r, const char *label, int state);
void draw_tab(Canvas *c, const Theme *t, Rect r, const char *label, int index, int state);
void draw_page(Canvas *c, const Theme *t, Rect r);
void draw_field(Canvas *c, const Theme *t, Rect r);
void draw_card(Canvas *c, const Theme *t, Rect r, int chosen);
/* A row that can be chosen in a list. */
void draw_row(Canvas *c, const Theme *t, Rect r, int chosen, int hot);
void draw_scrollbar(Canvas *c, const Theme *t, Rect r, int total, int shown, int at);
/* Text with the shadow of the TV look. */
void draw_text(Canvas *c, const Theme *t, int font, int x, int y, Color color, const char *s);
void draw_text_in(Canvas *c, const Theme *t, int font, Rect r, int align, Color color,
                  const char *s);

/* icons.c: the weather for a WMO code, in a square. */
void draw_sky(Canvas *c, const Theme *t, int x, int y, int size, int code, int is_day);
void draw_moon(Canvas *c, double x, double y, double radius, double lit, int waxing);

#endif

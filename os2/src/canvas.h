/* Drawing into memory. The window only copies the result to the screen, so
   every picture can be checked on another system. */
#ifndef CANVAS_H
#define CANVAS_H

typedef unsigned int Color;         /* 0xRRGGBB */

typedef struct {
    int x, y, w, h;
} Rect;

typedef struct {
    Color *px;                      /* rows from the top */
    int w, h;
    Rect clip;
} Canvas;

typedef struct {
    unsigned short code;
    int start;
    unsigned char w, h;
    signed char x, y;
    unsigned char advance;
} Glyph;

typedef struct {
    int ascent, height, count;
    const Glyph *glyph;
} Font;

enum { F_SMALL, F_TEXT, F_BOLD, F_HEAD, F_BIG, F_HUGE, FONT_SIZES };

extern const Font fonts[2 * FONT_SIZES];
extern const unsigned char *const font_bits;

int canvas_size(Canvas *c, int w, int h);   /* 0 when out of memory */
Rect clip_to(Canvas *c, Rect r);            /* returns the old one, for clip_back */
void clip_back(Canvas *c, Rect old);
Rect rect(int x, int y, int w, int h);

Color mix(Color a, Color b, double t);      /* t = 0 gives a */

void fill(Canvas *c, Rect r, Color color);
void shade(Canvas *c, Rect r, Color top, Color bottom);
/* Rounded corners, any of them: 1 top left, 2 top right, 4 bottom right, 8
   bottom left. alpha is 0 to 1. */
void round_shade(Canvas *c, Rect r, int radius, int corners, Color top, Color bottom,
                 double alpha);
void line(Canvas *c, double x0, double y0, double x1, double y1, double width, Color color);
void disc(Canvas *c, double x, double y, double radius, Color color);
void ring(Canvas *c, double x, double y, double radius, double width, Color color);

/* A smooth shape from a function that gives the distance to its edge, less
   than 0 inside. */
typedef double (*Shape)(double x, double y, const double *how);
void shape(Canvas *c, Rect box, Shape f, const double *how, Color top, Color bottom,
           double grow);

/* Text at the top left of its line. Returns where the next letter goes. */
int text(Canvas *c, int font, int x, int y, Color color, const char *s);
int text_width(int font, const char *s);
int text_height(int font);
/* align: -1 left, 0 middle, 1 right. Cuts long text off with dots. */
void text_in(Canvas *c, int font, Rect r, int align, Color color, const char *s);
/* Lines broken between words. Draws from the line `from`, returns how many
   lines there are in all. c may be 0 to only count them. */
int text_lines(Canvas *c, int font, Rect r, int from, Color color, const char *s);

#endif

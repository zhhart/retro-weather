/* The app without its window: it draws pages, takes clicks and keys, and asks
   for work to be done. The window calls these from one thread. */
#ifndef UI_H
#define UI_H
#include "canvas.h"
#include "data.h"

enum { PAGE_OVERVIEW, PAGE_HOURLY, PAGE_DAILY, PAGE_ALERTS, PAGE_PLACES, PAGE_SETTINGS, PAGES };
enum { KEY_LEFT = 1, KEY_RIGHT, KEY_UP, KEY_DOWN, KEY_PAGEUP, KEY_PAGEDOWN, KEY_HOME, KEY_END,
       KEY_ENTER, KEY_ESCAPE, KEY_BACKSPACE, KEY_DELETE, KEY_TAB };

/* Work for a second thread: fill in the result and hand it back. */
typedef struct {
    int search;             /* 1: find text; 0: read the weather at place */
    char text[128];
    Place place;
    int count;              /* places found, or -1 */
    Place found[MAX_FOUND];
    Report *report;
    char error[256];
} Job;

void job_run(Job *job);

void ui_start(const char *settings_file);
void ui_stop(int width, int height);        /* saves the window size */
const Settings *ui_settings(void);

int ui_job(Job *job);                       /* 1 when there is work to start */
void ui_done(Job *job);
void ui_tick(unsigned long ms);             /* any clock that counts up */

void ui_paint(Canvas *c);
/* The moving line at the bottom. 0 when nothing moved; else *r has changed. */
int ui_ticker(Canvas *c, Rect *r);
int ui_changed(void);                       /* 1 once after something changed */

void ui_move(int x, int y);
void ui_leave(void);
void ui_press(int x, int y);
void ui_drag(int x, int y);                 /* with the button down */
void ui_release(void);
void ui_scroll(int lines);
void ui_key(int key);
void ui_type(const char *utf8);

void ui_page(int page);
int ui_current_page(void);
void ui_refresh(void);
void ui_find(void);                         /* puts the cursor in the place field */

#endif

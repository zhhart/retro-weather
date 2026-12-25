/* weatherpm.exe: the window, for Presentation Manager. ui.c draws into memory;
   this copies the picture to the window and passes on clicks and keys. */
#define INCL_DOS
#define INCL_DOSERRORS
#define INCL_WIN
#define INCL_GPI
#include <os2.h>
#include <process.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "system.h"
#include "theme.h"
#include "ui.h"
#include "version.h"
#include "weatherpm.h"

#define WM_JOB_DONE (WM_USER + 1)
#define TIMER 1
#define TITLE "Retro Weather"
#ifndef WM_MOUSELEAVE
#define WM_MOUSELEAVE 0x041F
#endif

static HAB hab;
static HWND frame, client;
static Canvas canvas;
static unsigned char *bits;         /* what the screen gets: 24 bits, rows from the bottom */
static LONG bits_row, bits_w, bits_h;
static int stale = 1;               /* the canvas has to be drawn again */

static Job job;                     /* the worker's while job_running */
static int job_running;
static HEV job_ready;

/* ----------------------------------------------------------------- worker */

/* Reads from the internet, so that the window never waits. */
static void worker(void *unused)
{
    ULONG posts;
    (void)unused;
    while (DosWaitEventSem(job_ready, SEM_INDEFINITE_WAIT) == NO_ERROR) {
        DosResetEventSem(job_ready, &posts);
        job_run(&job);
        WinPostMsg(client, WM_JOB_DONE, 0, 0);
    }
}

static void start_job(void)
{
    if (!job_running && ui_job(&job)) {
        job_running = 1;
        DosPostEventSem(job_ready);
    }
}

/* ---------------------------------------------------------------- drawing */

static int resize(int w, int h)
{
    unsigned char *more;
    LONG row = (w * 3 + 3) & ~3;
    if (w < 1 || h < 1)
        return 0;
    if (bits == 0 || w != bits_w || h != bits_h) {
        more = malloc(row * h);
        if (more == 0)
            return 0;
        free(bits);
        bits = more;
        bits_row = row;
        bits_w = w;
        bits_h = h;
    }
    stale = 1;
    return canvas_size(&canvas, w, h);
}

/* Copies a part of the canvas to the bitmap for the screen. */
static void convert(Rect r)
{
    int x, y;
    for (y = r.y; y < r.y + r.h; y++) {
        const Color *from = canvas.px + (size_t)y * canvas.w + r.x;
        unsigned char *to = bits + (size_t)(bits_h - 1 - y) * bits_row + r.x * 3;
        for (x = 0; x < r.w; x++) {
            Color c = *from++;
            *to++ = (unsigned char)c;
            *to++ = (unsigned char)(c >> 8);
            *to++ = (unsigned char)(c >> 16);
        }
    }
}

static void paint(HWND hwnd)
{
    RECTL r;
    HPS hps;
    BITMAPINFOHEADER2 head;
    POINTL at[4];

    if (stale && bits) {
        ui_paint(&canvas);
        convert(rect(0, 0, canvas.w, canvas.h));
        stale = 0;
    }
    hps = WinBeginPaint(hwnd, NULLHANDLE, &r);
    if (r.xLeft < 0)
        r.xLeft = 0;
    if (r.yBottom < 0)
        r.yBottom = 0;
    if (r.xRight > bits_w)
        r.xRight = bits_w;
    if (r.yTop > bits_h)
        r.yTop = bits_h;
    if (bits && r.xLeft < r.xRight && r.yBottom < r.yTop) {
        memset(&head, 0, sizeof head);
        head.cbFix = sizeof head;
        head.cx = bits_w;
        head.cy = bits_h;
        head.cPlanes = 1;
        head.cBitCount = 24;
        head.ulCompression = BCA_UNCOMP;
        /* On the screen the far corner belongs to the area; in the bitmap it
           does not. */
        at[0].x = r.xLeft;
        at[0].y = r.yBottom;
        at[1].x = r.xRight - 1;
        at[1].y = r.yTop - 1;
        at[2].x = r.xLeft;
        at[2].y = r.yBottom;
        at[3].x = r.xRight;
        at[3].y = r.yTop;
        GpiDrawBits(hps, bits, (PBITMAPINFO2)&head, 4, at, ROP_SRCCOPY, BBO_IGNORE);
    }
    WinEndPaint(hps);
}

/* Called after everything that may have changed the app. */
static void follow_up(HWND hwnd)
{
    start_job();
    if (ui_changed()) {
        stale = 1;
        WinInvalidateRect(hwnd, NULL, FALSE);
    }
}

static void tick(HWND hwnd)
{
    ULONG ms = 0;
    Rect r;
    RECTL area;
    DosQuerySysInfo(QSV_MS_COUNT, QSV_MS_COUNT, &ms, sizeof ms);
    ui_tick(ms);
    if (!stale && bits && ui_ticker(&canvas, &r)) {
        convert(r);
        area.xLeft = r.x;
        area.xRight = r.x + r.w;
        area.yBottom = bits_h - r.y - r.h;
        area.yTop = bits_h - r.y;
        WinInvalidateRect(hwnd, &area, FALSE);
    }
}

/* The sun behind a cloud, as the picture of the window. */
static void set_icon(void)
{
    Canvas dark, light;
    BITMAPINFOHEADER2 head;
    BITMAPINFO2 info;
    ULONG *px = 0;
    HBITMAP bitmap;
    HPOINTER pointer;
    HPS hps;
    int size = (int)WinQuerySysValue(HWND_DESKTOP, SV_CXICON), x, y;

    memset(&dark, 0, sizeof dark);
    memset(&light, 0, sizeof light);
    if (size < 16 || size > 256)
        return;
    if (canvas_size(&dark, size, size) && canvas_size(&light, size, size))
        px = malloc(size * size * 2 * sizeof *px);
    if (px == 0) {
        free(dark.px);
        free(light.px);
        return;
    }
    /* Where the picture is the same on black and on white, it is solid. */
    fill(&dark, rect(0, 0, size, size), 0x000000);
    fill(&light, rect(0, 0, size, size), 0xFFFFFF);
    draw_sky(&dark, &themes[0], 0, 0, size, 2, 1);
    draw_sky(&light, &themes[0], 0, 0, size, 2, 1);
    for (y = 0; y < size; y++)
        for (x = 0; x < size; x++) {
            Color d = dark.px[y * size + x], l = light.px[y * size + x];
            int through = (int)(l >> 8 & 255) - (int)(d >> 8 & 255) > 127;
            px[(size - 1 - y) * size + x] = through ? 0 : d;
            px[(2 * size - 1 - y) * size + x] = through ? 0xFFFFFFFF : 0;
        }
    memset(&head, 0, sizeof head);
    head.cbFix = sizeof head;
    head.cx = size;
    head.cy = 2 * size;
    head.cPlanes = 1;
    head.cBitCount = 32;
    head.ulCompression = BCA_UNCOMP;
    memset(&info, 0, sizeof info);
    memcpy(&info, &head, sizeof head);
    hps = WinGetPS(HWND_DESKTOP);
    bitmap = GpiCreateBitmap(hps, &head, CBM_INIT, (PBYTE)px, &info);
    if (bitmap != NULLHANDLE && bitmap != GPI_ERROR) {
        pointer = WinCreatePointer(HWND_DESKTOP, bitmap, TRUE, 0, 0);
        if (pointer != NULLHANDLE)
            WinSendMsg(frame, WM_SETICON, MPFROMLONG(pointer), 0);
        GpiDeleteBitmap(bitmap);
    }
    WinReleasePS(hps);
    free(px);
    free(dark.px);
    free(light.px);
}

/* ------------------------------------------------------------------ input */

/* 1 when the key was for the app. */
static int key(MPARAM mp1, MPARAM mp2)
{
    static const struct {
        int vk, key;
    } keys[] = {
        { VK_LEFT, KEY_LEFT }, { VK_RIGHT, KEY_RIGHT }, { VK_UP, KEY_UP }, { VK_DOWN, KEY_DOWN },
        { VK_PAGEUP, KEY_PAGEUP }, { VK_PAGEDOWN, KEY_PAGEDOWN }, { VK_HOME, KEY_HOME },
        { VK_END, KEY_END }, { VK_NEWLINE, KEY_ENTER }, { VK_ENTER, KEY_ENTER },
        { VK_ESC, KEY_ESCAPE }, { VK_BACKSPACE, KEY_BACKSPACE }, { VK_DELETE, KEY_DELETE },
        { VK_TAB, KEY_TAB },
    };
    USHORT flags = SHORT1FROMMP(mp1), code = SHORT1FROMMP(mp2), vk = SHORT2FROMMP(mp2);
    int i;
    if (flags & (KC_KEYUP | KC_ALT))
        return 0;
    if (flags & KC_VIRTUALKEY)
        for (i = 0; i < (int)(sizeof keys / sizeof keys[0]); i++)
            if (keys[i].vk == vk) {
                ui_key(keys[i].key);
                return 1;
            }
    if ((flags & KC_CHAR) && !(flags & KC_CTRL) && code >= 32 && code < 256 && code != 127) {
        char typed[2], wide[8];
        typed[0] = (char)code;
        typed[1] = 0;
        to_utf8(wide, sizeof wide, typed);
        ui_type(wide);
        return 1;
    }
    return 0;
}

static void command(HWND hwnd, int id)
{
    if (id >= CMD_PAGE && id < CMD_PAGE + PAGES)
        ui_page(id - CMD_PAGE);
    else if (id == CMD_REFRESH)
        ui_refresh();
    else if (id == CMD_FIND)
        ui_find();
    else if (id == CMD_EXIT)
        WinPostMsg(hwnd, WM_CLOSE, 0, 0);
    else if (id == CMD_ABOUT)
        WinMessageBox(HWND_DESKTOP, frame,
                      (PSZ)"Retro Weather for ArcaOS and OS/2\nVersion " VERSION "\n\n"
                      "Forecasts, air quality and place search: Open-Meteo.com (CC BY 4.0)\n"
                      "Alerts: US National Weather Service",
                      (PSZ)TITLE, 0, MB_OK | MB_INFORMATION | MB_MOVEABLE);
}

static MRESULT EXPENTRY window(HWND hwnd, ULONG msg, MPARAM mp1, MPARAM mp2)
{
    /* The mouse counts from the bottom, and can be outside while captured. */
    int x = (SHORT)SHORT1FROMMP(mp1), y = (int)bits_h - 1 - (SHORT)SHORT2FROMMP(mp1);

    switch (msg) {
    case WM_ERASEBACKGROUND:
        return MRFROMSHORT(FALSE);      /* the picture covers everything */
    case WM_PAINT:
        paint(hwnd);
        return 0;
    case WM_SIZE:
        resize(SHORT1FROMMP(mp2), SHORT2FROMMP(mp2));
        WinInvalidateRect(hwnd, NULL, FALSE);
        return 0;
    case WM_TIMER:
        if (SHORT1FROMMP(mp1) != TIMER)
            break;
        tick(hwnd);
        follow_up(hwnd);
        return 0;
    case WM_JOB_DONE:
        ui_done(&job);
        job_running = 0;
        follow_up(hwnd);
        return 0;
    case WM_BUTTON1DOWN:
    case WM_BUTTON1DBLCLK:
        WinSetFocus(HWND_DESKTOP, hwnd);
        WinSetCapture(HWND_DESKTOP, hwnd);
        ui_press(x, y);
        follow_up(hwnd);
        return MRFROMSHORT(TRUE);
    case WM_BUTTON1UP:
        WinSetCapture(HWND_DESKTOP, NULLHANDLE);
        ui_release();
        return MRFROMSHORT(TRUE);
    case WM_MOUSEMOVE:
        ui_move(x, y);
        ui_drag(x, y);
        follow_up(hwnd);
        break;                          /* the default sets the arrow */
    case WM_MOUSELEAVE:
        ui_leave();
        follow_up(hwnd);
        break;
    case WM_VSCROLL:                    /* what mouse wheels send */
        switch (SHORT2FROMMP(mp2)) {
        case SB_LINEUP: ui_scroll(-1); break;
        case SB_LINEDOWN: ui_scroll(1); break;
        case SB_PAGEUP: ui_key(KEY_PAGEUP); break;
        case SB_PAGEDOWN: ui_key(KEY_PAGEDOWN); break;
        }
        follow_up(hwnd);
        return 0;
    case WM_CHAR:
        if (!key(mp1, mp2))
            break;
        follow_up(hwnd);
        return MRFROMSHORT(TRUE);
    case WM_COMMAND:
        command(hwnd, SHORT1FROMMP(mp1));
        follow_up(hwnd);
        return 0;
    }
    return WinDefWindowProc(hwnd, msg, mp1, mp2);
}

static void fail(const char *what)
{
    WinMessageBox(HWND_DESKTOP, HWND_DESKTOP, (PSZ)what, (PSZ)TITLE, 0, MB_OK | MB_ERROR);
}

int main(void)
{
    HMQ queue;
    QMSG msg;
    RECTL r;
    char file[300];
    LONG w, h, screen_w, screen_h;
    ULONG flags = FCF_TITLEBAR | FCF_SYSMENU | FCF_SIZEBORDER | FCF_MINMAX | FCF_TASKLIST |
                  FCF_MENU | FCF_ACCELTABLE;

    hab = WinInitialize(0);
    queue = WinCreateMsgQueue(hab, 0);
    if (queue == NULLHANDLE)
        return 1;
    program_file(file, sizeof file, SETTINGS_FILE);
    ui_start(file);
    if (DosCreateEventSem(NULL, &job_ready, 0, FALSE) != NO_ERROR ||
        !WinRegisterClass(hab, (PSZ)"RetroWeather", window, 0, 0) ||
        (frame = WinCreateStdWindow(HWND_DESKTOP, 0, &flags, (PSZ)"RetroWeather", (PSZ)TITLE, 0,
                                    NULLHANDLE, ID_MAIN, &client)) == NULLHANDLE) {
        fail("The window could not be opened.");
        return 1;
    }
    if (_beginthread(worker, NULL, 262144, NULL) == -1) {
        fail("The program could not start its second thread.");
        return 1;
    }
    set_icon();

    /* The saved size is that of the inside. */
    r.xLeft = 0;
    r.yBottom = 0;
    r.xRight = ui_settings()->width;
    r.yTop = ui_settings()->height;
    WinCalcFrameRect(frame, &r, FALSE);
    screen_w = WinQuerySysValue(HWND_DESKTOP, SV_CXSCREEN);
    screen_h = WinQuerySysValue(HWND_DESKTOP, SV_CYSCREEN);
    w = r.xRight - r.xLeft;
    h = r.yTop - r.yBottom;
    if (w > screen_w)
        w = screen_w;
    if (h > screen_h)
        h = screen_h;
    WinSetWindowPos(frame, HWND_TOP, (screen_w - w) / 2, (screen_h - h) / 2, w, h,
                    SWP_SIZE | SWP_MOVE | SWP_SHOW | SWP_ZORDER | SWP_ACTIVATE);
    WinStartTimer(hab, client, TIMER, 50);

    while (WinGetMsg(hab, &msg, NULLHANDLE, 0, 0))
        WinDispatchMsg(hab, &msg);

    WinStopTimer(hab, client, TIMER);
    {
        /* A maximized or minimized window keeps the size it had before. */
        SWP pos;
        int keep_w = ui_settings()->width, keep_h = ui_settings()->height;
        if (WinQueryWindowPos(frame, &pos) && !(pos.fl & (SWP_MINIMIZE | SWP_MAXIMIZE)) &&
            bits_w >= 640 && bits_h >= 440) {
            keep_w = (int)bits_w;
            keep_h = (int)bits_h;
        }
        ui_stop(keep_w, keep_h);
    }
    WinDestroyWindow(frame);
    WinDestroyMsgQueue(queue);
    WinTerminate(hab);
    return 0;
}

#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include "system.h"

#ifdef __OS2__
#define INCL_DOS
#include <os2.h>

void program_file(char *out, int len, const char *name)
{
    PTIB tib;
    PPIB pib;
    char *slash;
    DosGetInfoBlocks(&tib, &pib);
    if (DosQueryModuleName(pib->pib_hmte, len - 32, out) != 0)
        out[0] = 0;
    slash = strrchr(out, '\\');
    strcpy(slash ? slash + 1 : out, name);
}
#else
void program_file(char *out, int len, const char *name)
{
    const char *dir = getenv("WEATHER_DIR");
    snprintf(out, len, "%s/%s", dir ? dir : ".", name);
}
#endif

unsigned long next_letter(const char **s)
{
    const unsigned char *p = (const unsigned char *)*s;
    unsigned long c = *p++;
    int more = c >= 0xF0 ? 3 : c >= 0xE0 ? 2 : c >= 0xC0 ? 1 : 0;
    if (c >= 0x80) {
        if (more == 0) {
            c = '?';
        } else {
            c &= 0x3F >> more;
            while (more-- > 0) {
                if ((*p & 0xC0) != 0x80) {
                    c = '?';
                    break;
                }
                c = c << 6 | (*p++ & 0x3F);
            }
        }
    }
    *s = (const char *)p;
    return c;
}

int put_letter(char *out, unsigned long c)
{
    if (c < 0x80) {
        out[0] = (char)c;
        return 1;
    }
    if (c < 0x800) {
        out[0] = (char)(0xC0 | (c >> 6));
        out[1] = (char)(0x80 | (c & 63));
        return 2;
    }
    out[0] = (char)(0xE0 | (c >> 12));
    out[1] = (char)(0x80 | ((c >> 6) & 63));
    out[2] = (char)(0x80 | (c & 63));
    return 3;
}

/* Code page 850 from 0x80 on; 437 shares the common accented letters. */
static const unsigned short cp850[128] = {
    0xC7, 0xFC, 0xE9, 0xE2, 0xE4, 0xE0, 0xE5, 0xE7, 0xEA, 0xEB, 0xE8, 0xEF, 0xEE, 0xEC, 0xC4, 0xC5,
    0xC9, 0xE6, 0xC6, 0xF4, 0xF6, 0xF2, 0xFB, 0xF9, 0xFF, 0xD6, 0xDC, 0xF8, 0xA3, 0xD8, 0xD7, 0x192,
    0xE1, 0xED, 0xF3, 0xFA, 0xF1, 0xD1, 0xAA, 0xBA, 0xBF, 0xAE, 0xAC, 0xBD, 0xBC, 0xA1, 0xAB, 0xBB,
    '?', '?', '?', '?', '?', 0xC1, 0xC2, 0xC0, 0xA9, '?', '?', '?', '?', 0xA2, 0xA5, '?',
    '?', '?', '?', '?', '?', '?', 0xE3, 0xC3, '?', '?', '?', '?', '?', '?', '?', 0xA4,
    0xF0, 0xD0, 0xCA, 0xCB, 0xC8, 0x131, 0xCD, 0xCE, 0xCF, '?', '?', '?', '?', 0xA6, 0xCC, '?',
    0xD3, 0xDF, 0xD4, 0xD2, 0xF5, 0xD5, 0xB5, 0xFE, 0xDE, 0xDA, 0xDB, 0xD9, 0xFD, 0xDD, 0xAF, 0xB4,
    0xAD, 0xB1, '?', 0xBE, 0xB6, 0xA7, 0xF7, 0xB8, 0xB0, 0xA8, 0xB7, 0xB9, 0xB3, 0xB2, '?', 0xA0 };

void to_utf8(char *out, int len, const char *in)
{
    int n = 0;
    for (; *in && n < len - 4; in++) {
        unsigned char c = (unsigned char)*in;
#ifdef __OS2__
        n += put_letter(out + n, c < 0x80 ? c : cp850[c - 0x80]);
#else
        (void)cp850;
        out[n++] = c;
#endif
    }
    out[n] = 0;
}

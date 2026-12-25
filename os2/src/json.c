#include <stddef.h>
#include <stdlib.h>
#include <string.h>
#include "json.h"

#define DEPTH 64
#define PER_BLOCK 512

typedef struct Block {
    struct Block *next;
    int used;
    Json items[PER_BLOCK];
} Block;

/* What json_parse hands out is the root inside this. */
typedef struct {
    Block *blocks;
    Json root;
} Doc;

typedef struct {
    Doc *doc;
    char *p;
    int depth;
} Reader;

static Json *new_item(Reader *r)
{
    Block *b = r->doc->blocks;
    if (b == 0 || b->used == PER_BLOCK) {
        b = calloc(1, sizeof *b);
        if (b == 0)
            return 0;
        b->next = r->doc->blocks;
        r->doc->blocks = b;
    }
    return &b->items[b->used++];
}

static void space(Reader *r)
{
    while (*r->p == ' ' || *r->p == '\t' || *r->p == '\n' || *r->p == '\r')
        r->p++;
}

static int hex4(const char *p, unsigned long *v)
{
    int i;
    *v = 0;
    for (i = 0; i < 4; i++) {
        char c = p[i];
        int d = c >= '0' && c <= '9' ? c - '0' : c >= 'a' && c <= 'f' ? c - 'a' + 10
              : c >= 'A' && c <= 'F' ? c - 'A' + 10 : -1;
        if (d < 0)
            return 0;
        *v = *v * 16 + d;
    }
    return 1;
}

static char *put_utf8(char *o, unsigned long c)
{
    if (c < 0x80) {
        *o++ = (char)c;
    } else if (c < 0x800) {
        *o++ = (char)(0xC0 | (c >> 6));
        *o++ = (char)(0x80 | (c & 63));
    } else if (c < 0x10000) {
        *o++ = (char)(0xE0 | (c >> 12));
        *o++ = (char)(0x80 | ((c >> 6) & 63));
        *o++ = (char)(0x80 | (c & 63));
    } else {
        *o++ = (char)(0xF0 | (c >> 18));
        *o++ = (char)(0x80 | ((c >> 12) & 63));
        *o++ = (char)(0x80 | ((c >> 6) & 63));
        *o++ = (char)(0x80 | (c & 63));
    }
    return o;
}

/* Reads a string in place: the result is never longer than what was there. */
static char *read_string(Reader *r)
{
    char *start = ++r->p, *o = start;
    for (;;) {
        char c = *r->p++;
        unsigned long v, low;
        if (c == '"')
            break;
        if ((unsigned char)c < 32)
            return 0;
        if (c != '\\') {
            *o++ = c;
            continue;
        }
        c = *r->p++;
        switch (c) {
        case '"': case '\\': case '/': *o++ = c; break;
        case 'b': *o++ = '\b'; break;
        case 'f': *o++ = '\f'; break;
        case 'n': *o++ = '\n'; break;
        case 'r': *o++ = '\r'; break;
        case 't': *o++ = '\t'; break;
        case 'u':
            if (!hex4(r->p, &v))
                return 0;
            r->p += 4;
            if (v >= 0xD800 && v < 0xDC00) {
                if (r->p[0] == '\\' && r->p[1] == 'u' && hex4(r->p + 2, &low) &&
                    low >= 0xDC00 && low < 0xE000) {
                    v = 0x10000 + ((v - 0xD800) << 10) + (low - 0xDC00);
                    r->p += 6;
                } else {
                    v = '?';
                }
            } else if (v >= 0xDC00 && v < 0xE000) {
                v = '?';
            }
            /* A zero would end the string early. */
            o = put_utf8(o, v ? v : ' ');
            break;
        default:
            return 0;
        }
    }
    *o = 0;
    return start;
}

static int read_value(Reader *r, Json *v);

static int read_list(Reader *r, Json *v, char close)
{
    Json **tail = &v->child;
    r->p++;
    if (++r->depth > DEPTH)
        return 0;
    space(r);
    if (*r->p == close) {
        r->p++;
        r->depth--;
        return 1;
    }
    for (;;) {
        Json *item = new_item(r);
        if (item == 0)
            return 0;
        space(r);
        if (close == '}') {
            if (*r->p != '"')
                return 0;
            item->key = read_string(r);
            if (item->key == 0)
                return 0;
            space(r);
            if (*r->p++ != ':')
                return 0;
        }
        if (!read_value(r, item))
            return 0;
        *tail = item;
        tail = &item->next;
        v->count++;
        space(r);
        if (*r->p == ',') {
            r->p++;
            continue;
        }
        if (*r->p != close)
            return 0;
        r->p++;
        r->depth--;
        return 1;
    }
}

static int read_value(Reader *r, Json *v)
{
    space(r);
    switch (*r->p) {
    case '{':
        v->kind = J_OBJECT;
        return read_list(r, v, '}');
    case '[':
        v->kind = J_ARRAY;
        return read_list(r, v, ']');
    case '"':
        v->kind = J_STRING;
        v->text = read_string(r);
        return v->text != 0;
    case 't':
        v->kind = J_TRUE;
        if (strncmp(r->p, "true", 4) != 0)
            return 0;
        r->p += 4;
        return 1;
    case 'f':
        v->kind = J_FALSE;
        if (strncmp(r->p, "false", 5) != 0)
            return 0;
        r->p += 5;
        return 1;
    case 'n':
        v->kind = J_NULL;
        if (strncmp(r->p, "null", 4) != 0)
            return 0;
        r->p += 4;
        return 1;
    default:
        if (*r->p == '-' || (*r->p >= '0' && *r->p <= '9')) {
            char *end;
            v->kind = J_NUMBER;
            v->number = strtod(r->p, &end);
            if (end == r->p)
                return 0;
            r->p = end;
            return 1;
        }
        return 0;
    }
}

static void free_doc(Doc *d)
{
    while (d->blocks) {
        Block *b = d->blocks;
        d->blocks = b->next;
        free(b);
    }
    free(d);
}

Json *json_parse(char *text)
{
    Reader r;
    Doc *d = calloc(1, sizeof *d);
    if (d == 0)
        return 0;
    r.doc = d;
    r.p = text;
    r.depth = 0;
    if (read_value(&r, &d->root)) {
        space(&r);
        if (*r.p == 0)
            return &d->root;
    }
    free_doc(d);
    return 0;
}

void json_free(Json *root)
{
    if (root)
        free_doc((Doc *)((char *)root - offsetof(Doc, root)));
}

const Json *json_get(const Json *object, const char *key)
{
    const Json *j;
    if (object == 0 || object->kind != J_OBJECT)
        return 0;
    for (j = object->child; j; j = j->next)
        if (strcmp(j->key, key) == 0)
            return j;
    return 0;
}

const char *json_text(const Json *object, const char *key)
{
    const Json *j = json_get(object, key);
    return j && j->kind == J_STRING ? j->text : 0;
}

double json_number(const Json *object, const char *key, double other)
{
    const Json *j = json_get(object, key);
    return j && j->kind == J_NUMBER ? j->number : other;
}

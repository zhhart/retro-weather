/* HTTPS GET for the ArcaOS port. OS/2 uses the 32-bit TCP/IP stack
   (TCPIP32.DLL); the Linux half is there so the code can be tested. */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <ctype.h>
#include <time.h>

#ifdef __OS2__
#define INCL_DOS
#include <os2.h>
#include <types.h>
#include <sys/socket.h>
#include <sys/select.h>
#include <netinet/in.h>
#include <netdb.h>
#include <arpa/inet.h>
/* In TCPIP32.DLL, but only declared when the headers ask for BSD names. */
int _System os2_select(int *, int, int, int, long);
int _System soclose(int);
#else
#include <errno.h>
#include <netdb.h>
#include <netinet/in.h>
#include <poll.h>
#include <sys/socket.h>
#include <unistd.h>
#define soclose close
#endif

#include "mbedtls/ctr_drbg.h"
#include "mbedtls/entropy.h"
#include "mbedtls/error.h"
#include "mbedtls/sha256.h"
#include "mbedtls/ssl.h"

#include "net.h"
#include "version.h"

#define WAIT_MS 20000
#define MAX_REPLY (4L * 1024 * 1024)

extern const unsigned char roots_der[];
extern const unsigned int roots_len[];
extern const unsigned int roots_count;

static mbedtls_x509_crt roots;
static mbedtls_entropy_context entropy;
static mbedtls_ctr_drbg_context drbg;
static int ready;

static const char *user_agent = "retro-weather-os2/" VERSION " (open-source weather app)";

/* ------------------------------------------------------------ random seed */

void mbedtls_platform_zeroize(void *buf, size_t len)
{
    volatile unsigned char *p = buf;
    while (len--)
        *p++ = 0;
}

#ifdef __OS2__
mbedtls_ms_time_t mbedtls_ms_time(void)
{
    return (mbedtls_ms_time_t)time(0) * 1000;
}

struct tm *mbedtls_platform_gmtime_r(const mbedtls_time_t *t, struct tm *out)
{
    struct tm *r = gmtime(t);
    if (r == 0)
        return 0;
    *out = *r;
    return out;
}

static unsigned long cpu_flags(void);
#pragma aux cpu_flags = ".586" "mov eax,1" "cpuid" value [ecx] modify [eax ebx ecx edx];
static unsigned long cpu_ticks(void);
#pragma aux cpu_ticks = ".586" "rdtsc" value [eax] modify [eax edx];
/* The opcode of rdrand eax, then setc dl: *ok is 0 when the CPU had none. */
static unsigned long cpu_random(unsigned long *ok);
#pragma aux cpu_random = \
    "xor edx,edx" \
    "db 0fh,0c7h,0f0h" \
    "db 0fh,92h,0c2h" \
    "mov [ecx],edx" \
    parm [ecx] value [eax] modify [eax edx];

/* OS/2 has no random device. This uses the processor's random numbers when
   it has them, and always adds the small, unpredictable differences in how
   long the same work takes. */
int mbedtls_hardware_poll(void *data, unsigned char *out, size_t len, size_t *got)
{
    mbedtls_sha256_context sha;
    unsigned char block[32];
    size_t done = 0;
    int has_random = (cpu_flags() >> 30) & 1;

    (void)data;
    memset(block, 0, sizeof block);
    while (done < len) {
        ULONG info[QSV_MAX];
        QWORD timer;
        PTIB tib;
        PPIB pib;
        size_t n = len - done > 32 ? 32 : len - done;
        int i;

        mbedtls_sha256_init(&sha);
        mbedtls_sha256_starts(&sha, 0);
        DosQuerySysInfo(1, QSV_MAX, info, sizeof info);
        mbedtls_sha256_update(&sha, (unsigned char *)info, sizeof info);
        DosGetInfoBlocks(&tib, &pib);
        mbedtls_sha256_update(&sha, (unsigned char *)&pib->pib_ulpid, sizeof(ULONG));
        mbedtls_sha256_update(&sha, block, sizeof block);
        for (i = 0; i < 512; i++) {
            unsigned long v[4];
            v[0] = cpu_ticks();
            if ((i & 63) == 0)
                DosSleep(1);
            DosTmrQueryTime(&timer);
            v[1] = timer.ulLo;
            v[2] = cpu_ticks();
            v[3] = 0;
            if (has_random) {
                unsigned long ok = 0, r = cpu_random(&ok);
                if (ok)
                    v[3] = r;
            }
            mbedtls_sha256_update(&sha, (unsigned char *)v, sizeof v);
        }
        mbedtls_sha256_finish(&sha, block);
        mbedtls_sha256_free(&sha);
        memcpy(out + done, block, n);
        done += n;
    }
    *got = len;
    return 0;
}
#else
mbedtls_ms_time_t mbedtls_ms_time(void)
{
    return (mbedtls_ms_time_t)time(0) * 1000;
}

struct tm *mbedtls_platform_gmtime_r(const mbedtls_time_t *t, struct tm *out)
{
    return gmtime_r(t, out);
}

int mbedtls_hardware_poll(void *data, unsigned char *out, size_t len, size_t *got)
{
    FILE *f = fopen("/dev/urandom", "rb");
    (void)data;
    *got = f ? fread(out, 1, len, f) : 0;
    if (f)
        fclose(f);
    return *got == len ? 0 : -1;
}
#endif

/* ---------------------------------------------------------------- sockets */

static int wait_readable(int s)
{
#ifdef __OS2__
    int list[1];
    list[0] = s;
    return os2_select(list, 1, 0, 0, WAIT_MS) > 0;
#else
    struct pollfd p;
    p.fd = s;
    p.events = POLLIN;
    return poll(&p, 1, WAIT_MS) > 0;
#endif
}

static int sock_send(void *ctx, const unsigned char *buf, size_t len)
{
    int n = send(*(int *)ctx, (const char *)buf, len > 16384 ? 16384 : len, 0);
    return n < 0 ? MBEDTLS_ERR_SSL_INTERNAL_ERROR : n;
}

static int sock_recv(void *ctx, unsigned char *buf, size_t len)
{
    int s = *(int *)ctx, n;
    if (!wait_readable(s))
        return MBEDTLS_ERR_SSL_TIMEOUT;
    n = recv(s, (char *)buf, len > 16384 ? 16384 : len, 0);
    return n < 0 ? MBEDTLS_ERR_SSL_CONN_EOF : n;
}

static int dial(const char *host, int port, char *err, int errlen)
{
    struct sockaddr_in a;
    struct hostent *h = gethostbyname((char *)host);
    int s;

    if (h == 0 || h->h_addr_list[0] == 0) {
        snprintf(err, errlen, "Could not find %s. Check the internet connection.", host);
        return -1;
    }
    memset(&a, 0, sizeof a);
#ifdef __OS2__
    a.sin_len = sizeof a;
#endif
    a.sin_family = AF_INET;
    a.sin_port = htons((unsigned short)port);
    memcpy(&a.sin_addr, h->h_addr_list[0], 4);
    s = socket(AF_INET, SOCK_STREAM, 0);
    if (s < 0) {
        snprintf(err, errlen, "TCP/IP is not running.");
        return -1;
    }
    if (connect(s, (struct sockaddr *)&a, sizeof a) != 0) {
        soclose(s);
        snprintf(err, errlen, "Could not connect to %s.", host);
        return -1;
    }
    return s;
}

/* HTTPS_PROXY=http://host:port, the setting other programs use too. */
static int proxy(char *host, int len, int *port)
{
    const char *p = getenv("HTTPS_PROXY");
    char *c;
    if (p == 0 || *p == 0)
        return 0;
    if (strncmp(p, "http://", 7) == 0)
        p += 7;
    snprintf(host, len, "%s", p);
    c = strpbrk(host, "/");
    if (c)
        *c = 0;
    c = strchr(host, ':');
    *port = c ? atoi(c + 1) : 8080;
    if (c)
        *c = 0;
    return host[0] != 0;
}

static int open_host(const char *host, char *err, int errlen)
{
    char via[128], buf[512];
    int port, s, n = 0;

    if (!proxy(via, sizeof via, &port))
        return dial(host, 443, err, errlen);
    s = dial(via, port, err, errlen);
    if (s < 0)
        return s;
    snprintf(buf, sizeof buf, "CONNECT %s:443 HTTP/1.1\r\nHost: %s:443\r\n\r\n", host, host);
    if (sock_send(&s, (unsigned char *)buf, strlen(buf)) == (int)strlen(buf)) {
        /* One byte at a time: what follows the blank line belongs to TLS. */
        while (n < (int)sizeof buf - 1 && sock_recv(&s, (unsigned char *)buf + n, 1) == 1) {
            buf[++n] = 0;
            if (n >= 4 && memcmp(buf + n - 4, "\r\n\r\n", 4) == 0) {
                if (strncmp(buf, "HTTP/1.", 7) == 0 && atoi(buf + 9) == 200)
                    return s;
                break;
            }
        }
    }
    soclose(s);
    snprintf(err, errlen, "The proxy %s refused the connection to %s.", via, host);
    return -1;
}

/* ------------------------------------------------------------------ HTTPS */

static void tls_error(int code, const char *what, char *err, int errlen)
{
    char text[128];
    mbedtls_strerror(code, text, sizeof text);
    snprintf(err, errlen, "%s (%s)", what, text);
}

int net_init(char *err, int errlen)
{
    const unsigned char *p = roots_der;
    const char *extra;
    unsigned int i;
    int rc, good = 0;

    if (ready)
        return 0;
#ifdef __OS2__
    sock_init();
#endif
    mbedtls_x509_crt_init(&roots);
    mbedtls_entropy_init(&entropy);
    mbedtls_ctr_drbg_init(&drbg);
    rc = mbedtls_ctr_drbg_seed(&drbg, mbedtls_entropy_func, &entropy,
                               (const unsigned char *)user_agent, strlen(user_agent));
    if (rc != 0) {
        tls_error(rc, "Could not start secure connections", err, errlen);
        return -1;
    }
    for (i = 0; i < roots_count; i++) {
        if (mbedtls_x509_crt_parse_der_nocopy(&roots, p, roots_len[i]) == 0)
            good++;
        p += roots_len[i];
    }
    /* More certificates, for a company network or when the built-in ones age. */
    extra = getenv("WEATHER_CA_FILE");
    if (extra && *extra) {
        FILE *f = fopen(extra, "rb");
        if (f) {
            long n;
            char *text;
            fseek(f, 0, SEEK_END);
            n = ftell(f);
            fseek(f, 0, SEEK_SET);
            text = n > 0 && n < 2000000L ? malloc(n + 1) : 0;
            if (text) {
                n = (long)fread(text, 1, n, f);
                text[n] = 0;
                if (mbedtls_x509_crt_parse(&roots, (unsigned char *)text, n + 1) >= 0)
                    good++;
                free(text);
            }
            fclose(f);
        }
    }
    if (good == 0) {
        snprintf(err, errlen, "No certificates could be read.");
        return -1;
    }
    ready = 1;
    return 0;
}

/* Turns a chunked body into a plain one, in place. */
static long unchunk(char *b, long len)
{
    long in = 0, out = 0;
    for (;;) {
        char *end;
        unsigned long n;
        if (in >= len || !isxdigit((unsigned char)b[in]))
            return -1;
        n = strtoul(b + in, &end, 16);
        while (end < b + len && *end != '\n')
            end++;
        in = (long)(end - b) + 1;
        if (n == 0)
            break;
        if (n > (unsigned long)len || in + (long)n > len)
            return -1;
        memmove(b + out, b + in, n);
        out += (long)n;
        in += (long)n + 2;
    }
    b[out] = 0;
    return out;
}

/* The value of a header, or 0. Headers end at a zero byte. */
static const char *header(const char *h, const char *name)
{
    size_t n = strlen(name);
    while ((h = strchr(h, '\n')) != 0) {
        size_t i;
        h++;
        for (i = 0; i < n && tolower((unsigned char)h[i]) == name[i]; i++)
            ;
        if (i == n && h[n] == ':') {
            h += n + 1;
            while (*h == ' ')
                h++;
            return h;
        }
    }
    return 0;
}

static char *read_reply(mbedtls_ssl_context *ssl, int *status, char *err, int errlen)
{
    long cap = 65536, len = 0, body, want = -1;
    char *buf = malloc(cap + 1), *split;
    const char *v;
    int n;

    if (buf == 0) {
        snprintf(err, errlen, "Out of memory.");
        return 0;
    }
    body = 0;
    for (;;) {
        if (len == cap) {
            char *more = cap < MAX_REPLY ? realloc(buf, cap * 2 + 1) : 0;
            if (more == 0) {
                free(buf);
                snprintf(err, errlen, "The reply was too long.");
                return 0;
            }
            buf = more;
            cap *= 2;
        }
        n = mbedtls_ssl_read(ssl, (unsigned char *)buf + len, cap - len);
        if (n == MBEDTLS_ERR_SSL_WANT_READ || n == MBEDTLS_ERR_SSL_WANT_WRITE)
            continue;
        if (n == 0 || n == MBEDTLS_ERR_SSL_PEER_CLOSE_NOTIFY || n == MBEDTLS_ERR_SSL_CONN_EOF)
            break;
        if (n < 0) {
            tls_error(n, "The connection broke", err, errlen);
            free(buf);
            return 0;
        }
        len += n;
        buf[len] = 0;
        if (body == 0 && (split = strstr(buf, "\r\n\r\n")) != 0) {
            body = (long)(split - buf) + 4;
            split[2] = 0;
            v = header(buf, "content-length");
            if (v)
                want = atol(v);
        }
        if (body && want >= 0 && len - body >= want)
            break;
    }
    if (body == 0 || strncmp(buf, "HTTP/1.", 7) != 0 || (want >= 0 && len - body < want)) {
        free(buf);
        snprintf(err, errlen, "The reply was cut off.");
        return 0;
    }
    buf[len] = 0;
    *status = atoi(buf + 9);
    v = header(buf, "transfer-encoding");
    len -= body;
    if (want >= 0 && len > want)
        len = want;
    if (v && strncmp(v, "chunked", 7) == 0) {
        len = unchunk(buf + body, len);
        if (len < 0) {
            free(buf);
            snprintf(err, errlen, "The reply was cut off.");
            return 0;
        }
    }
    memmove(buf, buf + body, len);
    buf[len] = 0;
    return buf;
}

char *net_get(const char *host, const char *path, const char *accept, int *status,
              char *err, int errlen)
{
    mbedtls_ssl_context ssl;
    mbedtls_ssl_config conf;
    char *req = 0, *reply = 0;
    size_t need, sent = 0;
    int s, rc;

    *status = 0;
    if (net_init(err, errlen) != 0)
        return 0;
    s = open_host(host, err, errlen);
    if (s < 0)
        return 0;
    mbedtls_ssl_init(&ssl);
    mbedtls_ssl_config_init(&conf);
    rc = mbedtls_ssl_config_defaults(&conf, MBEDTLS_SSL_IS_CLIENT, MBEDTLS_SSL_TRANSPORT_STREAM,
                                     MBEDTLS_SSL_PRESET_DEFAULT);
    if (rc == 0) {
        mbedtls_ssl_conf_authmode(&conf, MBEDTLS_SSL_VERIFY_REQUIRED);
        mbedtls_ssl_conf_ca_chain(&conf, &roots, 0);
        mbedtls_ssl_conf_rng(&conf, mbedtls_ctr_drbg_random, &drbg);
        rc = mbedtls_ssl_setup(&ssl, &conf);
    }
    if (rc == 0)
        rc = mbedtls_ssl_set_hostname(&ssl, host);
    if (rc != 0) {
        tls_error(rc, "Could not start a secure connection", err, errlen);
        goto done;
    }
    mbedtls_ssl_set_bio(&ssl, &s, sock_send, sock_recv, 0);
    while ((rc = mbedtls_ssl_handshake(&ssl)) != 0) {
        unsigned long flags;
        if (rc == MBEDTLS_ERR_SSL_WANT_READ || rc == MBEDTLS_ERR_SSL_WANT_WRITE)
            continue;
        flags = mbedtls_ssl_get_verify_result(&ssl);
        if (rc == MBEDTLS_ERR_X509_CERT_VERIFY_FAILED &&
            (flags & (MBEDTLS_X509_BADCERT_EXPIRED | MBEDTLS_X509_BADCERT_FUTURE)))
            snprintf(err, errlen, "The certificate of %s is not valid for today's date. "
                     "Check the computer's clock.", host);
        else if (rc == MBEDTLS_ERR_X509_CERT_VERIFY_FAILED)
            snprintf(err, errlen, "The certificate of %s could not be trusted.", host);
        else
            tls_error(rc, "Could not make a secure connection", err, errlen);
        goto done;
    }
    need = strlen(path) + strlen(host) + strlen(accept) + strlen(user_agent) + 128;
    req = malloc(need);
    if (req == 0) {
        snprintf(err, errlen, "Out of memory.");
        goto done;
    }
    snprintf(req, need, "GET %s HTTP/1.1\r\nHost: %s\r\nUser-Agent: %s\r\nAccept: %s\r\n"
             "Connection: close\r\n\r\n", path, host, user_agent, accept);
    need = strlen(req);
    while (sent < need) {
        rc = mbedtls_ssl_write(&ssl, (unsigned char *)req + sent, need - sent);
        if (rc == MBEDTLS_ERR_SSL_WANT_READ || rc == MBEDTLS_ERR_SSL_WANT_WRITE)
            continue;
        if (rc <= 0) {
            tls_error(rc, "The connection broke", err, errlen);
            goto done;
        }
        sent += rc;
    }
    reply = read_reply(&ssl, status, err, errlen);
    mbedtls_ssl_close_notify(&ssl);
done:
    free(req);
    mbedtls_ssl_free(&ssl);
    mbedtls_ssl_config_free(&conf);
    soclose(s);
    return reply;
}

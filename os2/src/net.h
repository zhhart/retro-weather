/* HTTPS GET for the ArcaOS port: sockets, an optional proxy, TLS 1.2. */
#ifndef NET_H
#define NET_H

/* Reads the certificates and seeds the random numbers. 0 when it worked. */
int net_init(char *err, int errlen);

/* Fetches a page. The text is malloc'ed and ends with a zero byte.
   Returns 0 when the page could not be read; err says why. A reply with an
   HTTP error keeps its text, and *status holds the number. */
char *net_get(const char *host, const char *path, const char *accept, int *status,
              char *err, int errlen);

#endif

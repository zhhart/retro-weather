/* The few things that differ between OS/2 and the Linux test build. */
#ifndef SYSTEM_H
#define SYSTEM_H

#define SETTINGS_FILE "weather.ini"

/* The full name of a file in the program's own folder. */
void program_file(char *out, int len, const char *name);

/* Text typed in the current code page, as UTF-8. */
void to_utf8(char *out, int len, const char *in);

/* Reads one letter of UTF-8 and moves past it. */
unsigned long next_letter(const char **s);
int put_letter(char *out, unsigned long c);

#endif

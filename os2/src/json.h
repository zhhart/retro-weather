/* A small JSON reader. Every value lives in one block, freed at once. */
#ifndef JSON_H
#define JSON_H

typedef enum { J_NULL, J_FALSE, J_TRUE, J_NUMBER, J_STRING, J_ARRAY, J_OBJECT } JsonKind;

typedef struct Json {
    JsonKind kind;
    double number;
    const char *text;       /* J_STRING, as UTF-8 */
    const char *key;        /* the name, when it is in an object */
    struct Json *child;     /* first member of an array or object */
    struct Json *next;
    int count;
} Json;

/* Reads the text, which is changed and must stay until json_free. 0 when it
   is not valid JSON. */
Json *json_parse(char *text);
void json_free(Json *root);

/* These accept 0 and return 0 when there is nothing there. */
const Json *json_get(const Json *object, const char *key);
const char *json_text(const Json *object, const char *key);
double json_number(const Json *object, const char *key, double other);

#endif

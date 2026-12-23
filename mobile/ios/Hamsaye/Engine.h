#include <stdbool.h>
typedef void (*hamsaye_notify)(const char *title, const char *body, const char *chat);
typedef bool (*hamsaye_open)(const char *path);
/// Returns the address of the interface (release it with hamsaye_free) or NULL.
char *hamsaye_start(const char *data, const char *downloads, const char *name, const char *locale, hamsaye_notify notify, hamsaye_open open);
void hamsaye_free(char *p);
void hamsaye_stop(void);
void hamsaye_wake(void);

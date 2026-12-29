#include <stddef.h>

// Ask with buttons, a line for each. A document that isn't empty can be
// scrolled. The result is the number of the button.
int dialog_ask(const char *title, const char *text, const char *document, const char *buttons);
// Let the player choose a file. 0 if there is none.
int dialog_file(const char *text, char *path, size_t most);
// Show that something is going on until it is done.
void dialog_wait(const char *text, int (*is_done)(void *), void *context);

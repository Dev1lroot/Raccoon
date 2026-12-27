/* SPDX-License-Identifier: AGPL-3.0-or-later
 * Raccoon inside another program: a page (HTML, CSS, JavaScript) drawn into a picture whose empty parts are see-through,
 * for the program to lay over its own drawing. One view at a time. Every function may be called from one thread; the page
 * itself runs on threads of its own and never holds the caller up.
 */
#ifndef RACCOON_EMBED_H
#define RACCOON_EMBED_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct RaccoonView RaccoonView;

/* A file of the page's by its path ("index.html", "img/heart.png"): its bytes and their number, or NULL (404). Called from
 * other threads, several at once; the bytes must stay until the view is closed. */
typedef const uint8_t *(*RaccoonFile)(void *user, const char *path, size_t *size);

enum { RACCOON_CTRL = 1, RACCOON_SHIFT = 2, RACCOON_ALT = 4, RACCOON_META = 8 };

/* bridge: a script that evaluates to a function (post) => receive, run before any of the page's own; post(text) comes out of
 * raccoon_message, receive(text) is called with what raccoon_send is given. scale: pixels a CSS pixel. */
RaccoonView *raccoon_open(uint32_t width, uint32_t height, float scale, const char *page, const char *bridge, RaccoonFile file, void *user);
void raccoon_close(RaccoonView *v);

void raccoon_resize(RaccoonView *v, uint32_t width, uint32_t height, float scale);
/* The pointer, in pixels of the picture. button: 0 left, 1 middle, 2 right. */
void raccoon_mouse_move(RaccoonView *v, float x, float y);
void raccoon_mouse_leave(RaccoonView *v);
void raccoon_mouse_button(RaccoonView *v, int button, int down, int mods);
void raccoon_wheel(RaccoonView *v, float dy);   /* CSS pixels, down positive */
/* key and code as a KeyboardEvent has them ("a", "KeyA"); text: what it types, or NULL. */
void raccoon_key(RaccoonView *v, const char *key, const char *code, int mods, const char *text);

void raccoon_send(RaccoonView *v, const char *text);
/* The page's next message, or NULL; stays until the next call. */
const char *raccoon_message(RaccoonView *v);

/* A new picture since the last call: its pixels (RGBA8, premultiplied, rows from the top), else NULL. They stay until the next
 * call. */
const uint8_t *raccoon_picture(RaccoonView *v, uint32_t *width, uint32_t *height);
int raccoon_over_link(const RaccoonView *v);
int raccoon_editing(const RaccoonView *v);

/* What the page keeps in localStorage, as text to save and give back (before raccoon_open). */
const char *raccoon_storage(RaccoonView *v);
void raccoon_set_storage(const char *saved);

#ifdef __cplusplus
}
#endif
#endif

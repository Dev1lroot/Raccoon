# rquickjs-sys 0.15.0, patched for Raccoon

This is rquickjs-sys 0.15.0 from crates.io (MIT, QuickJS-ng inside), used
through `[patch.crates-io]` in the workspace `Cargo.toml`. Only the files the
build needs are kept: the QuickJS-ng tests, docs, tools and the WASI libc
used for wasm targets were left out.

## Patches to `quickjs/quickjs.c`

All changes are marked with `Raccoon:` comments.

### Shared function source text

QuickJS keeps each function's source text so `Function.prototype.toString`
can return it. Upstream, every function stores a private copy of its own
text, so a function nested three levels deep is stored three times
(its own copy plus the copies inside its two enclosing functions).

Now, while parsing, functions only point into the parser's input. After a
successful parse, `js_share_sources` gives each outermost function one
reference-counted `JSSourceBuf` holding its text, and points every nested
function into it. Top-level code that is not inside a function (such as
large inline JSON data) is not kept at all, as before.

`toString()` output is unchanged byte for byte.

### Firefox-style stack traces

`Error.prototype.stack` uses Firefox's format, `name@file:line:col` with one
frame per line, no frames for built-in (native) functions, and no name for
top-level code. Code compiled by `eval()` or `new Function()` is named like
Firefox names it: `<caller file> line <caller line> > eval` (or
`> Function`), instead of `<input>`. The prelude also removes V8's
`Error.stackTraceLimit` and `Error.prepareStackTrace`, which Firefox lacks.

## Build script

`build.rs` now also declares `rerun-if-changed=quickjs`; upstream it only
watches environment variables, so edits to the C sources were not rebuilt.

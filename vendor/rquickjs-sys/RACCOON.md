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

### Arrays that contain themselves

`join`, `toString` and `toLocaleString` of an array give an empty string for
an array that is being joined already, as in browsers, instead of recursing.

### Atoms added at the end

`fileName`, `lineNumber` and `columnNumber` (error positions, as Firefox
has them) are new atoms in `quickjs-atom.h`. They sit after the last
upstream plain atom, just before `Private_brand`: the precompiled builtins
(`builtin-*.h`, e.g. `Array.fromAsync`, `Iterator.zip`) refer to built-in
atoms by index, so inserting atoms anywhere earlier breaks them.

## Build script

`build.rs` now also declares `rerun-if-changed=quickjs`; upstream it only
watches environment variables, so edits to the C sources were not rebuilt.

## Firefox-compatible errors

- **Expression decompiler** (`js_decompile_fault`): when a property access
  on `null`/`undefined` or a call of a non-function fails, the current
  function's bytecode is replayed up to the faulting instruction to recover
  the source text of the operand, so messages read like Firefox's:
  `can't access property "y", o.x is undefined`, `o.m is not a function`,
  `g is not a constructor`. Builtins that reject a callback name the value
  (`1 is not a function`).
- **Error locations**: errors get own `fileName`, `lineNumber` and
  `columnNumber` data properties ahead of `message`; `new Error(msg, file,
  line)` is honoured. Frames of the browser's own JavaScript (evaluated as
  `eval_script`) are left out of stacks and locations, like native frames.
- **Columns**: a call is reported at its callee (`m` in `o.m()`, `(` in
  `f()`, `new` in `new C()`), and the tokenizer now gives punctuators their
  own column (upstream gave `(` the column of the preceding identifier).
- Native accessors print as `function name() { [native code] }` without
  the `get `/`set ` prefix.
- Debugging aids: `RACCOON_QJS_THROW_LOG=<substring>` prints every engine
  error raised in matching code; `RACCOON_QJS_EVAL_LOG=<substring>` prints
  the source given to `eval`/`Function` from matching callers.

## Hidden internal properties

Own properties whose name starts with `__rc_` are left out of
`JS_GetOwnPropertyNamesInternal`, and with it out of `Object.keys`,
`getOwnPropertyNames`, `Reflect.ownKeys`, `for…in`, JSON and spreading. The
browser's Web API layer keeps its internal state under such names (the
node id of a DOM wrapper is `__rc_id`), so page-visible objects list the
same keys as in Firefox.

Frames of the browser's own code (`eval_script`, and code it builds with
`new Function`, like the media module) are treated as native code in stack
traces.

## More debugging aids

- `RACCOON_QJS_THROW_LOG=<substr>` also prints values thrown with `throw`
  (`raccoon[qjs-throwv]`) when any frame on the stack comes from a matching
  file. With `RACCOON_QJS_THROW_STACK=1` the innermost frame's object
  arguments are described too.
- `RACCOON_QJS_EVAL_DUMP=<dir>` writes eval/Function sources longer than
  2000 characters whole to `<dir>/eval-NNNN.js` (with `RACCOON_QJS_EVAL_LOG`).
- `RACCOON_QJS_WATCH_PROP=<name>` prints a stack whenever code from a
  `RACCOON_QJS_THROW_LOG` file stores a primitive into a property of that name.

## GC before the memory limit (`js_trigger_gc`)

QuickJS sets the next GC threshold to 1.5× the heap after each collection,
which can be above `malloc_limit`: a page then fails with "out of memory"
while cyclic garbage is still held. With a limit set, the threshold is capped
at 7/8 of the limit (or 1/32 of the limit above the current heap once the
heap is past that), so collections run before the limit is reached.

## Buffers lent by the host

An `ArrayBuffer` made without a release function (`JS_NewArrayBuffer` with no
`realloc_func`) shows memory that belongs to the host: a
`WebAssembly.Memory`. `transfer` and its variants throw a TypeError for it.
Otherwise the new buffer would point to memory the host can free.

## Extra bundled bindings

`src/bindings/` also holds bindings generated with bindgen for
`i686-pc-windows-gnu`, `aarch64-linux-android`, `x86_64-linux-android` and
`i686-linux-android`. `aarch64-pc-windows-gnullvm` reuses the
`x86_64-pc-windows-gnu` file: both are LLP64 MinGW targets with the same
layout, and bindgen cannot parse the `gnullvm` triple.

The GC threshold patch avoids the name `near`, which Windows headers define
as a macro.

// SPDX-License-Identifier: AGPL-3.0-or-later
//! WebAssembly, run by the wasmi interpreter.
//!
//! The objects a page sees are in js/wasm.js, loaded when a page first
//! compiles something; they know modules, functions, memories, tables and
//! globals here by number. Everything of a page lives in one store and goes
//! with the page.
//!
//! `Memory.buffer` is the memory itself, not a copy. When a memory grows it
//! may move, so before page scripts run again [`State::sync`] detaches the
//! buffers that are out of date. QuickJS lets no script take such a buffer
//! over (`transfer`, see vendor/rquickjs-sys/RACCOON.md).

use std::cell::{Cell, RefCell, UnsafeCell};
use std::collections::HashMap;
use std::ptr::{null_mut, NonNull};
use std::rc::Rc;

use rquickjs::convert::List;
use rquickjs::function::Rest;
use rquickjs::{qjs, Array, BigInt, Coerced, Ctx, Function, Object, Persistent, TypedArray, Value};
use wasmi::errors::{ErrorKind, LimiterError};
use wasmi::{
    AsContextMut, Caller, CompilationMode, Config, Engine, Error, Extern, ExternRef, ExternType, Func, FuncType, Global, GlobalType, Instance, Memory, MemoryType, Module, Mutability, Nullable, Ref, RefType,
    ResourceLimiter, ResumableCall, Store, StoreContextMut, Table, TableType, TrapCode, Val, ValType,
};

const SCRIPT: &str = include_str!("js/wasm.js");
/// Work between two looks at the time limit: some milliseconds.
const SLICE: u64 = 5_000_000;
/// A module's start function cannot be paused; it gets this much.
const START: u64 = 3_000_000_000;
/// Calls from scripts to WebAssembly to scripts and so on.
const MAX_DEPTH: u32 = 150;
const MAX_TABLE: usize = 10_000_000;

type Js<T> = rquickjs::Result<T>;
type Cx<'a> = StoreContextMut<'a, Host>;

/// Bounds what a page's memories take together.
struct Host {
    used: usize,
    limit: usize,
}

impl ResourceLimiter for Host {
    fn memory_growing(&mut self, current: usize, desired: usize, maximum: Option<usize>) -> Result<bool, LimiterError> {
        let used = self.used.saturating_add(desired.saturating_sub(current));
        let ok = used <= self.limit && maximum.is_none_or(|m| desired <= m);
        if ok {
            self.used = used;
        }
        Ok(ok)
    }

    fn table_growing(&mut self, _: usize, desired: usize, maximum: Option<usize>) -> Result<bool, LimiterError> {
        Ok(desired <= maximum.unwrap_or(MAX_TABLE).min(MAX_TABLE))
    }

    fn instances(&self) -> usize {
        10_000
    }

    fn tables(&self) -> usize {
        100_000
    }

    fn memories(&self) -> usize {
        10_000
    }
}

/// A buffer scripts have of a memory, and what it points to.
struct View {
    buffer: Persistent<Value<'static>>,
    at: *mut u8,
    len: usize,
}

/// A script's function threw; the value is in [`State::thrown`].
#[derive(Debug)]
struct Threw;

impl std::fmt::Display for Threw {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("a script threw")
    }
}

impl wasmi::errors::HostError for Threw {}

/// Handles of one kind by number; the same one always has the same number.
struct Ids<T> {
    list: Vec<T>,
    known: HashMap<String, u32>,
}

impl<T: Copy + std::fmt::Debug> Ids<T> {
    fn id(&mut self, t: T) -> u32 {
        // wasmi's handles are numbers, but it only tells them to people.
        *self.known.entry(format!("{t:?}")).or_insert_with(|| {
            self.list.push(t);
            self.list.len() as u32 - 1
        })
    }

    fn get(&self, id: u32) -> Option<T> {
        self.list.get(id as usize).copied()
    }
}

impl<T> Default for Ids<T> {
    fn default() -> Self {
        Ids { list: Vec::new(), known: HashMap::new() }
    }
}

struct State {
    engine: Engine,
    store: UnsafeCell<Store<Host>>,
    /// The store as the innermost running script function got it.
    inner: Cell<*mut Cx<'static>>,
    /// The context of the innermost call.
    js: Cell<*mut qjs::JSContext>,
    depth: Cell<u32>,
    modules: RefCell<Vec<Module>>,
    funcs: RefCell<Ids<Func>>,
    memories: RefCell<Ids<Memory>>,
    tables: RefCell<Ids<Table>>,
    globals: RefCell<Ids<Global>>,
    views: RefCell<HashMap<u32, View>>,
    /// Scripts' functions given to modules.
    imports: RefCell<Vec<Persistent<Function<'static>>>>,
    thrown: RefCell<Option<Persistent<Value<'static>>>>,
    /// Makes an error object of (kind, message).
    error: Persistent<Function<'static>>,
}

thread_local! {
    static STATE: RefCell<Option<Rc<State>>> = const { RefCell::new(None) };
    static STOP: RefCell<Option<Rc<dyn Fn() -> bool>>> = const { RefCell::new(None) };
    static LIMIT: Cell<usize> = const { Cell::new(64 << 20) };
}

/// Ask `f` now and then whether to stop; memories get `limit` bytes in all.
pub fn watch(limit: usize, f: Rc<dyn Fn() -> bool>) {
    LIMIT.with(|l| l.set(limit));
    STOP.with(|s| *s.borrow_mut() = Some(f));
}

/// Let go of the page's WebAssembly, before its script engine goes.
pub fn close() {
    let s = STATE.with(|s| s.borrow_mut().take());
    drop(s);
    STOP.with(|s| s.borrow_mut().take());
}

fn state(ctx: &Ctx<'_>) -> Js<Rc<State>> {
    STATE.with(|s| s.borrow().clone()).ok_or_else(|| rquickjs::Exception::throw_type(ctx, "WebAssembly is gone"))
}

fn config() -> Config {
    let mut c = Config::default();
    // Functions are translated when first called: large modules start fast.
    c.consume_fuel(true).compilation_mode(CompilationMode::LazyTranslation).wasm_multi_memory(true).set_max_recursion_depth(20_000);
    c
}

fn kind(t: &ExternType) -> &'static str {
    match t {
        ExternType::Func(_) => "function",
        ExternType::Memory(_) => "memory",
        ExternType::Table(_) => "table",
        ExternType::Global(_) => "global",
    }
}

fn val_type(t: &ValType) -> &'static str {
    match t {
        ValType::I32 => "i32",
        ValType::I64 => "i64",
        ValType::F32 => "f32",
        ValType::F64 => "f64",
        ValType::V128 => "v128",
        ValType::FuncRef => "funcref",
        ValType::ExternRef => "externref",
    }
}

fn type_of(name: &str) -> Option<ValType> {
    Some(match name {
        "i32" => ValType::I32,
        "i64" => ValType::I64,
        "f32" => ValType::F32,
        "f64" => ValType::F64,
        "anyfunc" | "funcref" => ValType::FuncRef,
        "externref" => ValType::ExternRef,
        _ => return None,
    })
}

fn trap(code: TrapCode) -> (&'static str, String) {
    let text = match code {
        TrapCode::UnreachableCodeReached => "unreachable executed",
        TrapCode::MemoryOutOfBounds => "index out of bounds",
        TrapCode::TableOutOfBounds => "table index is out of bounds",
        TrapCode::IndirectCallToNull => "indirect call to null",
        TrapCode::IntegerDivisionByZero => "integer divide by zero",
        TrapCode::IntegerOverflow => "integer overflow",
        TrapCode::BadConversionToInteger => "invalid conversion to integer",
        TrapCode::BadSignature => "indirect call signature mismatch",
        TrapCode::StackOverflow => return ("RangeError", "too much recursion".into()),
        other => return ("RuntimeError", other.to_string()),
    };
    ("RuntimeError", text.into())
}

impl State {
    fn new<'js>(ctx: &Ctx<'js>, error: Function<'js>) -> Rc<State> {
        let engine = Engine::new(&config());
        let mut store = Store::new(&engine, Host { used: 0, limit: LIMIT.with(Cell::get) });
        store.limiter(|h| h);
        Rc::new(State {
            engine,
            store: UnsafeCell::new(store),
            inner: Cell::new(null_mut()),
            js: Cell::new(null_mut()),
            depth: Cell::new(0),
            modules: Default::default(),
            funcs: Default::default(),
            memories: Default::default(),
            tables: Default::default(),
            globals: Default::default(),
            views: Default::default(),
            imports: Default::default(),
            thrown: Default::default(),
            error: Persistent::save(ctx, error),
        })
    }

    /// Work with the store. Scripts may run inside `f` only by way of
    /// [`State::script`], which passes its own view of the store on.
    fn with<R>(&self, f: impl FnOnce(Cx<'_>) -> R) -> R {
        // SAFETY: one thread. The store is borrowed either from its place, if
        // no WebAssembly runs, or from what the innermost host call was lent,
        // which that call does not touch while scripts run (see `script`).
        unsafe {
            let p = self.inner.get();
            if p.is_null() { f((*self.store.get()).as_context_mut()) } else { f((*p).as_context_mut()) }
        }
    }

    fn fail(&self, ctx: &Ctx<'_>, kind: &str, text: &str) -> rquickjs::Error {
        let make = || self.error.clone().restore(ctx)?.call::<_, Value>((kind, text));
        match make() {
            Ok(v) => ctx.throw(v),
            Err(e) => e,
        }
    }

    /// What went wrong, as an exception.
    fn raise(&self, ctx: &Ctx<'_>, e: Error, other: &str) -> rquickjs::Error {
        if let Some(v) = self.thrown.borrow_mut().take().filter(|_| e.downcast_ref::<Threw>().is_some()) {
            return match v.restore(ctx) {
                Ok(v) => ctx.throw(v),
                Err(e) => e,
            };
        }
        let (kind, text) = match (e.as_trap_code(), e.kind()) {
            (Some(c), _) => trap(c),
            (_, ErrorKind::Memory(_) | ErrorKind::Table(_)) if other != "LinkError" => ("RangeError", e.to_string()),
            _ => (other, e.to_string()),
        };
        self.fail(ctx, kind, &text)
    }

    /// Detach the buffers of memories that have grown.
    fn sync(&self, ctx: &Ctx<'_>) {
        let mut views = self.views.borrow_mut();
        if views.is_empty() {
            return;
        }
        let mems = self.memories.borrow();
        self.with(|cx| {
            views.retain(|id, v| {
                let now = mems.get(*id).map(|m| (m.data_ptr(&cx), m.data_size(&cx)));
                let same = now == Some((v.at, v.len));
                if !same {
                    detach(ctx, v);
                }
                same
            })
        });
    }

    fn call<'js>(&self, ctx: &Ctx<'js>, f: Func, args: &[Value<'js>]) -> Js<Value<'js>> {
        if self.depth.get() >= MAX_DEPTH {
            return Err(self.fail(ctx, "RangeError", "too much recursion"));
        }
        let ty = self.with(|cx| f.ty(&cx));
        let none = Value::new_undefined(ctx.clone());
        let mut input = Vec::with_capacity(ty.params().len());
        for (i, t) in ty.params().iter().enumerate() {
            input.push(self.to_wasm(ctx, args.get(i).unwrap_or(&none), t)?);
        }
        let mut out: Vec<Val> = ty.results().iter().map(|t| Val::default_for_ty(*t)).collect();
        self.depth.set(self.depth.get() + 1);
        let before = self.js.replace(ctx.as_raw().as_ptr());
        let mut stopped = false;
        let r = self.with(|mut cx| {
            cx.set_fuel(SLICE)?;
            let mut r = f.call_resumable(&mut cx, &input, &mut out)?;
            loop {
                r = match r {
                    ResumableCall::Finished => return Ok(()),
                    ResumableCall::HostTrap(t) => return Err(t.into_host_error()),
                    ResumableCall::OutOfFuel(c) => {
                        // The script that called is stopped next, for good.
                        if STOP.with(|s| s.borrow().clone()).is_some_and(|f| f()) {
                            stopped = true;
                            return Err(Error::new("interrupted"));
                        }
                        cx.set_fuel(SLICE.max(c.required_fuel()))?;
                        c.resume(&mut cx, &mut out)?
                    }
                };
            }
        });
        self.js.set(before);
        self.depth.set(self.depth.get() - 1);
        self.sync(ctx);
        if stopped {
            let e = self.fail(ctx, "RuntimeError", "interrupted");
            let v = ctx.catch();
            // SAFETY: a value of this context. The page cannot catch it.
            unsafe { qjs::JS_SetUncatchableError(ctx.as_raw().as_ptr(), v.as_raw()) };
            ctx.throw(v);
            return Err(e);
        }
        r.map_err(|e| self.raise(ctx, e, "RuntimeError"))?;
        match &out[..] {
            [] => Ok(none),
            [v] => self.to_js(ctx, v),
            many => {
                let a = Array::new(ctx.clone())?;
                for (i, v) in many.iter().enumerate() {
                    a.set(i, self.to_js(ctx, v)?)?;
                }
                Ok(a.into_value())
            }
        }
    }

    /// WebAssembly calls the script function `i`.
    fn script(&self, i: usize, mut caller: Caller<'_, Host>, args: &[Val], out: &mut [Val]) -> Result<(), Error> {
        let Some(js) = NonNull::new(self.js.get()) else { return Err(Error::new("no script runs")) };
        // SAFETY: the context of the script call this happens in.
        let ctx = unsafe { Ctx::from_raw(js) };
        let mut cx = caller.as_context_mut();
        // SAFETY: only the lifetime changes. The pointer is used while `cx`
        // lives and is not used otherwise, and taken back below.
        let before = self.inner.replace((&mut cx as *mut Cx<'_>).cast());
        self.sync(&ctx);
        let run = || -> Js<()> {
            let f = self.imports.borrow().get(i).cloned().ok_or(rquickjs::Error::Unknown)?.restore(&ctx)?;
            let args = args.iter().map(|v| self.to_js(&ctx, v)).collect::<Js<Vec<_>>>()?;
            let v: Value = f.call((Rest(args),))?;
            match out {
                [] => {}
                [o] => *o = self.to_wasm(&ctx, &v, &o.ty())?,
                many => {
                    // js/wasm.js made an array of it.
                    let a = v.into_array().ok_or(rquickjs::Error::Unknown)?;
                    if a.len() != many.len() {
                        return Err(rquickjs::Exception::throw_type(&ctx, "wrong number of values returned to WebAssembly"));
                    }
                    for (i, o) in many.iter_mut().enumerate() {
                        *o = self.to_wasm(&ctx, &a.get::<Value>(i)?, &o.ty())?;
                    }
                }
            }
            Ok(())
        };
        let r = run();
        self.inner.set(before);
        // Calls made meanwhile may have used it up.
        let _ = cx.set_fuel(SLICE);
        r.map_err(|e| {
            if matches!(e, rquickjs::Error::Exception) {
                *self.thrown.borrow_mut() = Some(Persistent::save(&ctx, ctx.catch()));
                return Error::host(Threw);
            }
            Error::new(e.to_string())
        })
    }

    fn to_js<'js>(&self, ctx: &Ctx<'js>, v: &Val) -> Js<Value<'js>> {
        let ctx = ctx.clone();
        let number = |id: Option<u32>| id.map_or_else(|| Value::new_null(ctx.clone()), |i| Value::new_int(ctx.clone(), i as i32));
        Ok(match v {
            Val::I32(v) => Value::new_int(ctx, *v),
            Val::I64(v) => BigInt::from_i64(ctx, *v)?.into_value(),
            Val::F32(v) => Value::new_float(ctx, f32::from(*v) as f64),
            Val::F64(v) => Value::new_float(ctx, f64::from(*v)),
            Val::V128(_) => return Err(rquickjs::Exception::throw_type(&ctx, "cannot pass v128 to or from JS")),
            // References go by number; js/wasm.js knows what they are.
            Val::FuncRef(f) => number(f.val().map(|f| self.funcs.borrow_mut().id(*f))),
            Val::ExternRef(r) => number(r.val().and_then(|r| self.with(|cx| r.data(&cx).downcast_ref::<u32>().copied()))),
        })
    }

    fn to_wasm<'js>(&self, ctx: &Ctx<'js>, v: &Value<'js>, ty: &ValType) -> Js<Val> {
        let float = |v: &Value<'js>| match v.as_number() {
            Some(n) => Ok(n),
            None => v.get::<Coerced<f64>>().map(|c| c.0),
        };
        Ok(match ty {
            ValType::I32 => Val::I32(match v.as_int() {
                Some(i) => i,
                None => v.get::<Coerced<i32>>()?.0,
            }),
            ValType::I64 => {
                let mut n = 0i64;
                // SAFETY: a value of this context; the function throws for what is no BigInt.
                if unsafe { qjs::JS_ToBigInt64(ctx.as_raw().as_ptr(), &mut n, v.as_raw()) } != 0 {
                    return Err(rquickjs::Error::Exception);
                }
                Val::I64(n)
            }
            ValType::F32 => Val::F32((float(v)? as f32).into()),
            ValType::F64 => Val::F64(float(v)?.into()),
            ValType::V128 => return Err(rquickjs::Exception::throw_type(ctx, "cannot pass v128 to or from JS")),
            ValType::FuncRef => Val::FuncRef(match v.as_int().and_then(|i| self.funcs.borrow().get(i as u32)) {
                Some(f) => Nullable::Val(f),
                None => Nullable::Null,
            }),
            ValType::ExternRef => Val::ExternRef(match v.as_int() {
                Some(i) => Nullable::Val(self.with(|cx| ExternRef::new(cx, i as u32))),
                None => Nullable::Null,
            }),
        })
    }

    fn to_ref<'js>(&self, ctx: &Ctx<'js>, v: &Value<'js>, ty: RefType) -> Js<Ref> {
        Ok(match self.to_wasm(ctx, v, &if ty == RefType::Func { ValType::FuncRef } else { ValType::ExternRef })? {
            Val::FuncRef(f) => Ref::Func(f),
            Val::ExternRef(e) => Ref::Extern(e),
            _ => Ref::null(ty),
        })
    }

    fn id_of(&self, e: Extern) -> u32 {
        match e {
            Extern::Func(f) => self.funcs.borrow_mut().id(f),
            Extern::Memory(m) => self.memories.borrow_mut().id(m),
            Extern::Table(t) => self.tables.borrow_mut().id(t),
            Extern::Global(g) => self.globals.borrow_mut().id(g),
        }
    }

    fn instantiate<'js>(&self, ctx: &Ctx<'js>, module: u32, imports: Vec<Value<'js>>) -> Js<Vec<(String, u32)>> {
        let m = self.modules.borrow().get(module as usize).cloned().ok_or(rquickjs::Error::Unknown)?;
        let mut given = Vec::with_capacity(imports.len());
        for (i, v) in m.imports().zip(&imports) {
            let id = v.as_int().map(|i| i as u32);
            let e = match i.ty() {
                ExternType::Func(ty) => match (id, v.as_function()) {
                    (Some(id), _) => self.funcs.borrow().get(id).map(Extern::Func),
                    (_, Some(f)) => {
                        let n = self.imports.borrow().len();
                        self.imports.borrow_mut().push(Persistent::save(ctx, f.clone()));
                        Some(Extern::Func(self.with(|cx| {
                            Func::new(cx, ty.clone(), move |caller, args, out| {
                                let s = STATE.with(|s| s.borrow().clone()).ok_or_else(|| Error::new("the page is gone"))?;
                                s.script(n, caller, args, out)
                            })
                        })))
                    }
                    _ => None,
                },
                ExternType::Memory(_) => id.and_then(|i| self.memories.borrow().get(i)).map(Extern::Memory),
                ExternType::Table(_) => id.and_then(|i| self.tables.borrow().get(i)).map(Extern::Table),
                ExternType::Global(_) => id.and_then(|i| self.globals.borrow().get(i)).map(Extern::Global),
            };
            given.push(e.ok_or_else(|| self.fail(ctx, "LinkError", &format!("import object field '{}' is not a {}", i.name(), kind(i.ty()))))?);
        }
        if self.depth.get() >= MAX_DEPTH {
            return Err(self.fail(ctx, "RangeError", "too much recursion"));
        }
        self.depth.set(self.depth.get() + 1);
        let before = self.js.replace(ctx.as_raw().as_ptr());
        let r = self.with(|mut cx| {
            cx.set_fuel(START)?;
            Instance::new(&mut cx, &m, &given)
        });
        self.js.set(before);
        self.depth.set(self.depth.get() - 1);
        self.sync(ctx);
        let inst = r.map_err(|e| self.raise(ctx, e, "LinkError"))?;
        let found: Vec<(String, Extern)> = self.with(|cx| m.exports().filter_map(|e| Some((e.name().to_owned(), inst.get_export(&cx, e.name())?))).collect());
        Ok(found.into_iter().map(|(n, e)| (n, self.id_of(e))).collect())
    }

    fn buffer<'js>(&self, ctx: &Ctx<'js>, id: u32) -> Js<Value<'js>> {
        if let Some(v) = self.views.borrow().get(&id) {
            return v.buffer.clone().restore(ctx);
        }
        let m = self.memories.borrow().get(id).ok_or(rquickjs::Error::Unknown)?;
        let (at, len) = self.with(|cx| (m.data_ptr(&cx), m.data_size(&cx)));
        // SAFETY: `at` is good for `len` bytes until the memory grows; `sync`
        // detaches the buffer then. Without a release function QuickJS never
        // frees it or lets it be transferred. An empty one may dangle.
        let v = unsafe {
            let raw = qjs::JS_NewArrayBuffer(ctx.as_raw().as_ptr(), at, len as _, 0, None, null_mut(), false);
            if qjs::JS_IsException(raw) {
                return Err(rquickjs::Error::Exception);
            }
            Value::from_raw(ctx.clone(), raw)
        };
        self.views.borrow_mut().insert(id, View { buffer: Persistent::save(ctx, v.clone()), at, len });
        Ok(v)
    }
}

fn detach(ctx: &Ctx<'_>, v: &View) {
    if let Ok(b) = v.buffer.clone().restore(ctx) {
        // SAFETY: a buffer of this context.
        unsafe { qjs::JS_DetachArrayBuffer(ctx.as_raw().as_ptr(), b.as_raw()) }
    }
}

pub fn install<'js>(ctx: &Ctx<'js>, h: &Object<'js>) -> Js<()> {
    macro_rules! def {
        ($name:literal, |$ctx:ident, $s:ident $(, $a:ident : $t:ty)*| -> $ret:ty $body:block) => {
            h.set($name, Function::new(ctx.clone(), |$ctx: Ctx<'js> $(, $a: $t)*| -> Js<$ret> {
                let $s = state(&$ctx)?;
                $body
            })?)?;
        };
    }
    h.set("wasmScript", Function::new(ctx.clone(), || SCRIPT)?)?;
    h.set("wasmStart", Function::new(ctx.clone(), |ctx: Ctx<'js>, error: Function<'js>| {
        let s = State::new(&ctx, error);
        STATE.with(|x| *x.borrow_mut() = Some(s));
    })?)?;
    def!("wasmValidate", |_ctx, s, data: TypedArray<'js, u8>| -> bool {
        // SAFETY: no script runs meanwhile.
        Ok(unsafe { data.as_bytes() }.is_some_and(|b| Module::validate(&s.engine, b).is_ok()))
    });
    def!("wasmCompile", |ctx, s, data: TypedArray<'js, u8>| -> u32 {
        // SAFETY: no script runs meanwhile.
        let r = Module::new(&s.engine, unsafe { data.as_bytes() }.unwrap_or(&[]));
        let m = r.map_err(|e| s.fail(&ctx, "CompileError", &e.to_string()))?;
        let mut l = s.modules.borrow_mut();
        l.push(m);
        Ok(l.len() as u32 - 1)
    });
    // [module, name, kind, type]: the type of a global, or the results of a function.
    def!("wasmImports", |_ctx, s, m: u32| -> Vec<Vec<String>> {
        let l = s.modules.borrow();
        let m = l.get(m as usize).ok_or(rquickjs::Error::Unknown)?;
        Ok(m.imports().map(|i| {
            let ty = match i.ty() {
                ExternType::Global(g) => format!("{}{}", if g.mutability().is_mut() { "mut " } else { "" }, val_type(&g.content())),
                ExternType::Func(f) => format!("{}>{}", names(f.params()), names(f.results())),
                _ => String::new(),
            };
            vec![i.module().to_owned(), i.name().to_owned(), kind(i.ty()).to_owned(), ty]
        }).collect())
    });
    // By name, not in the module's order: wasmi does not keep that.
    def!("wasmExports", |_ctx, s, m: u32| -> Vec<Vec<String>> {
        let l = s.modules.borrow();
        let m = l.get(m as usize).ok_or(rquickjs::Error::Unknown)?;
        Ok(m.exports().map(|e| vec![e.name().to_owned(), kind(e.ty()).to_owned()]).collect())
    });
    def!("wasmCustom", |ctx, s, m: u32, name: String| -> Vec<rquickjs::ArrayBuffer<'js>> {
        let l = s.modules.borrow();
        let m = l.get(m as usize).ok_or(rquickjs::Error::Unknown)?;
        m.custom_sections().filter(|c| c.name() == name).map(|c| rquickjs::ArrayBuffer::new_copy(ctx.clone(), c.data())).collect()
    });
    // The numbers of the exports, in order.
    def!("wasmInstantiate", |ctx, s, m: u32, imports: Vec<Value<'js>>| -> Vec<u32> {
        Ok(s.instantiate(&ctx, m, imports)?.into_iter().map(|e| e.1).collect())
    });
    // The function itself, and "params>results".
    def!("wasmFunc", |ctx, s, id: u32| -> List<(Function<'js>, String)> {
        let f = s.funcs.borrow().get(id).ok_or(rquickjs::Error::Unknown)?;
        let ty: FuncType = s.with(|cx| f.ty(&cx));
        let js = Function::new(ctx.clone(), move |ctx: Ctx<'js>, args: Rest<Value<'js>>| state(&ctx)?.call(&ctx, f, &args.0))?;
        Ok(List((js.with_name(id.to_string())?.with_length(ty.params().len())?, format!("{}>{}", names(ty.params()), names(ty.results())))))
    });
    def!("wasmMemory", |ctx, s, min: u32, max: Option<u32>| -> u32 {
        let m = s.with(|cx| Memory::new(cx, MemoryType::new(min, max))).map_err(|_| s.fail(&ctx, "RangeError", "WebAssembly.Memory: out of memory"))?;
        Ok(s.id_of(Extern::Memory(m)))
    });
    def!("wasmBuffer", |ctx, s, id: u32| -> Value<'js> { s.buffer(&ctx, id) });
    def!("wasmGrow", |ctx, s, id: u32, by: u32| -> f64 {
        let m = s.memories.borrow().get(id).ok_or(rquickjs::Error::Unknown)?;
        // The old buffer goes even if nothing is added.
        if let Some(v) = s.views.borrow_mut().remove(&id) {
            detach(&ctx, &v);
        }
        s.with(|cx| m.grow(cx, by as u64)).map(|n| n as f64).map_err(|_| s.fail(&ctx, "RangeError", "WebAssembly.Memory.grow(): failed to grow memory"))
    });
    def!("wasmTable", |ctx, s, ty: String, min: u32, max: Option<u32>, v: Value<'js>| -> u32 {
        let ty = if ty == "externref" { RefType::Extern } else { RefType::Func };
        let v = s.to_ref(&ctx, &v, ty)?;
        let t = s.with(|cx| Table::new(cx, TableType::new(ty, min, max), v)).map_err(|_| s.fail(&ctx, "RangeError", "WebAssembly.Table: too large"))?;
        Ok(s.id_of(Extern::Table(t)))
    });
    // [length, is it for externref?]
    def!("wasmTableInfo", |_ctx, s, id: u32| -> List<(f64, bool)> {
        let t = s.tables.borrow().get(id).ok_or(rquickjs::Error::Unknown)?;
        Ok(List(s.with(|cx| (t.size(&cx) as f64, t.ty(&cx).element() == RefType::Extern))))
    });
    def!("wasmTableGet", |ctx, s, id: u32, i: u32| -> Value<'js> {
        let t = s.tables.borrow().get(id).ok_or(rquickjs::Error::Unknown)?;
        match s.with(|cx| t.get(&cx, i as u64)) {
            Some(Ref::Func(f)) => s.to_js(&ctx, &Val::FuncRef(f)),
            Some(Ref::Extern(e)) => s.to_js(&ctx, &Val::ExternRef(e)),
            None => Err(s.fail(&ctx, "RangeError", "WebAssembly.Table.get: index out of bounds")),
        }
    });
    def!("wasmTableSet", |ctx, s, id: u32, i: u32, v: Value<'js>| -> () {
        let t = s.tables.borrow().get(id).ok_or(rquickjs::Error::Unknown)?;
        let v = s.to_ref(&ctx, &v, s.with(|cx| t.ty(&cx).element()))?;
        s.with(|cx| t.set(cx, i as u64, v)).map_err(|_| s.fail(&ctx, "RangeError", "WebAssembly.Table.set: index out of bounds"))
    });
    def!("wasmTableGrow", |ctx, s, id: u32, by: u32, v: Value<'js>| -> f64 {
        let t = s.tables.borrow().get(id).ok_or(rquickjs::Error::Unknown)?;
        let v = s.to_ref(&ctx, &v, s.with(|cx| t.ty(&cx).element()))?;
        s.with(|cx| t.grow(cx, by as u64, v)).map(|n| n as f64).map_err(|_| s.fail(&ctx, "RangeError", "WebAssembly.Table.grow: failed to grow table"))
    });
    def!("wasmGlobal", |ctx, s, ty: String, mutable: bool, v: Value<'js>| -> u32 {
        let ty = type_of(&ty).ok_or_else(|| rquickjs::Exception::throw_type(&ctx, "WebAssembly.Global: bad value type"))?;
        let v = s.to_wasm(&ctx, &v, &ty)?;
        let g = s.with(|cx| Global::new(cx, v, if mutable { Mutability::Var } else { Mutability::Const }));
        Ok(s.id_of(Extern::Global(g)))
    });
    // [type, may it change?]
    def!("wasmGlobalInfo", |_ctx, s, id: u32| -> List<(String, bool)> {
        let g = s.globals.borrow().get(id).ok_or(rquickjs::Error::Unknown)?;
        let ty: GlobalType = s.with(|cx| g.ty(&cx));
        Ok(List((val_type(&ty.content()).to_owned(), ty.mutability().is_mut())))
    });
    def!("wasmGlobalGet", |ctx, s, id: u32| -> Value<'js> {
        let g = s.globals.borrow().get(id).ok_or(rquickjs::Error::Unknown)?;
        let v = s.with(|cx| g.get(&cx));
        s.to_js(&ctx, &v)
    });
    def!("wasmGlobalSet", |ctx, s, id: u32, v: Value<'js>| -> () {
        let g = s.globals.borrow().get(id).ok_or(rquickjs::Error::Unknown)?;
        let v = s.to_wasm(&ctx, &v, &s.with(|cx| g.ty(&cx).content()))?;
        s.with(|cx| g.set(cx, v)).map_err(|_| rquickjs::Exception::throw_type(&ctx, "can't set value of immutable global"))
    });
    Ok(())
}

fn names(l: &[ValType]) -> String {
    l.iter().map(val_type).collect::<Vec<_>>().join(",")
}

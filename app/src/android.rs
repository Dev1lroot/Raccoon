// SPDX-License-Identifier: AGPL-3.0-or-later
//! What goes through Java on Android: the system's file chooser
//! and links from other apps (packaging/android/RaccoonActivity.java).

use std::path::PathBuf;
use std::sync::mpsc::{channel, Sender};
use std::sync::{Mutex, OnceLock};

use jni::objects::{JClass, JObject, JString, JValue};
use jni::{jni_sig, jni_str, EnvUnowned, JavaVM};
use raccoon_net::Url;
use winit::event_loop::EventLoopProxy;
use winit::platform::android::activity::AndroidApp;

use crate::browser::UserEvent;

static APP: OnceLock<AndroidApp> = OnceLock::new();
type Answer = Option<Vec<PathBuf>>;
static WAITING: Mutex<Option<Sender<Answer>>> = Mutex::new(None);

/// Where links go; until the browser runs, the last one waits here.
enum Links {
    Early(Option<Url>),
    Open(EventLoopProxy<UserEvent>),
}
static LINKS: Mutex<Links> = Mutex::new(Links::Early(None));

/// Returns the link the app was started with.
pub fn init(app: AndroidApp, proxy: EventLoopProxy<UserEvent>) -> Option<Url> {
    let _ = APP.set(app);
    match std::mem::replace(&mut *LINKS.lock().unwrap_or_else(|e| e.into_inner()), Links::Open(proxy)) {
        Links::Early(u) => u,
        Links::Open(_) => None,
    }
}

#[no_mangle]
extern "system" fn Java_org_raccoon_browser_RaccoonActivity_linkOpened<'l>(mut env: EnvUnowned<'l>, _class: JClass<'l>, url: JString<'l>) {
    let _ = env.with_env(|env| -> jni::errors::Result<()> {
        // Any app can send these: web pages only.
        let Some(url) = Url::parse(&url.try_to_string(env)?).ok().filter(|u| matches!(u.scheme(), "http" | "https")) else { return Ok(()) };
        match &mut *LINKS.lock().unwrap_or_else(|e| e.into_inner()) {
            Links::Early(u) => *u = Some(url),
            Links::Open(p) => drop(p.send_event(UserEvent::Link(url))),
        }
        Ok(())
    });
}

/// Shows the file chooser and waits for it. None: there is none.
pub fn choose_files(multiple: bool, accept: &str) -> Answer {
    let app = APP.get()?;
    let (tx, rx) = channel();
    *WAITING.lock().unwrap_or_else(|e| e.into_inner()) = Some(tx);
    // SAFETY: both pointers stay valid while the app runs; the activity is a
    // global reference the glue code owns, so it is not deleted here.
    let vm = unsafe { JavaVM::from_raw(app.vm_as_ptr() as _) };
    let asked = vm.attach_current_thread(|env| -> jni::errors::Result<()> {
        let activity = std::mem::ManuallyDrop::new(unsafe { JObject::from_raw(env, app.activity_as_ptr() as _) });
        let accept = env.new_string(accept)?;
        let args = [JValue::Object(&accept), JValue::Bool(multiple)];
        let r = env.call_method(&*activity, jni_str!("pickFiles"), jni_sig!("(Ljava/lang/String;Z)V"), &args);
        if r.is_err() {
            env.exception_clear();
        }
        r.map(drop)
    });
    if let Err(e) = asked {
        eprintln!("raccoon: no file chooser: {e}");
        return None;
    }
    // A new question drops the old sender, which ends the old wait.
    rx.recv().unwrap_or_else(|_| Some(Vec::new()))
}

#[no_mangle]
extern "system" fn Java_org_raccoon_browser_RaccoonActivity_filesChosen<'l>(mut env: EnvUnowned<'l>, _class: JClass<'l>, paths: JString<'l>) {
    let _ = env.with_env(|env| -> jni::errors::Result<()> {
        let answer = if paths.is_null() { None } else { Some(paths.try_to_string(env)?.lines().map(PathBuf::from).collect()) };
        if let Some(tx) = WAITING.lock().unwrap_or_else(|e| e.into_inner()).take() {
            let _ = tx.send(answer);
        }
        Ok(())
    });
}

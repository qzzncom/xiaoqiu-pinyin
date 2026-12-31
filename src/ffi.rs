// Every session belongs to its IMK controller. Calls arrive serially on the
// AppKit main thread. The client copies JSON before the next call.
use crate::engine::{Runtime, Session};
use serde_json::Value;
use std::{
    cell::RefCell,
    ffi::{c_char, c_void, CStr, CString},
    panic::{catch_unwind, AssertUnwindSafe},
    path::Path,
    ptr,
    sync::{Arc, OnceLock},
};
static INSTANCE: OnceLock<Arc<Runtime>> = OnceLock::new();
thread_local! {static OUTPUT:RefCell<CString>=RefCell::new(CString::default());}
fn result(s: String) -> *const c_char {
    OUTPUT.with(|o| {
        let mut x = o.borrow_mut();
        *x = CString::new(s).unwrap_or_default();
        x.as_ptr()
    })
}
unsafe fn string<'a>(p: *const c_char) -> &'a str {
    if p.is_null() {
        ""
    } else {
        CStr::from_ptr(p).to_str().unwrap_or("")
    }
}
#[no_mangle]
pub unsafe extern "C" fn xq_init(resources: *const c_char, dir: *const c_char) {
    let _ =
        catch_unwind(
            || match Runtime::new(Path::new(string(resources)), Path::new(string(dir))) {
                Ok(rt) => {
                    let _ = INSTANCE.set(rt);
                }
                Err(e) => eprintln!("Xiaoqiu startup: {e}"),
            },
        );
}
#[no_mangle]
pub extern "C" fn xq_session() -> *mut c_void {
    INSTANCE
        .get()
        .map(|r| Box::into_raw(Box::new(Session::new(r.clone()))).cast())
        .unwrap_or(ptr::null_mut())
}
#[no_mangle]
pub unsafe extern "C" fn xq_destroy(p: *mut c_void) {
    if !p.is_null() {
        drop(Box::from_raw(p.cast::<Session>()));
    }
}
unsafe fn visit(p: *mut c_void, f: impl FnOnce(&mut Session) -> Option<Value>) -> *const c_char {
    if p.is_null() {
        return ptr::null();
    }
    catch_unwind(AssertUnwindSafe(|| {
        f(&mut *p.cast::<Session>())
            .map(|v| result(v.to_string()))
            .unwrap_or(ptr::null())
    }))
    .unwrap_or(ptr::null())
}
#[no_mangle]
pub unsafe extern "C" fn xq_set_fuzzy(p: *mut c_void, mask: u32) {
    if let Some(session) = p.cast::<Session>().as_mut() {
        session.set_fuzzy(mask);
    }
}
#[no_mangle]
pub unsafe extern "C" fn xq_key(
    p: *mut c_void,
    code: i32,
    t: *const c_char,
    flags: u32,
) -> *const c_char {
    visit(p, |s| Some(s.key(code, string(t), flags)))
}
#[no_mangle]
pub unsafe extern "C" fn xq_poll(p: *mut c_void) -> *const c_char {
    visit(p, Session::poll)
}
#[no_mangle]
pub unsafe extern "C" fn xq_reset(p: *mut c_void, commit: i32) -> *const c_char {
    visit(p, |s| Some(s.reset(commit != 0)))
}
#[no_mangle]
pub unsafe extern "C" fn xq_select(p: *mut c_void, slot: i32) -> *const c_char {
    visit(p, |s| Some(s.select(slot as usize)))
}
#[no_mangle]
pub extern "C" fn xq_status() -> *const c_char {
    result(
        INSTANCE
            .get()
            .map(|r| r.status())
            .unwrap_or_else(|| "词库加载失败".into()),
    )
}

#[no_mangle]
pub unsafe extern "C" fn xq_review(p: *mut c_void, op: i32) -> *const c_char {
    visit(p, |s| s.review(op))
}

#[no_mangle]
pub unsafe extern "C" fn xq_set_learning(p: *mut c_void, enabled: i32) {
    if let Some(session) = p.cast::<Session>().as_mut() {
        session.set_learning(enabled != 0);
    }
}

#[no_mangle]
pub unsafe extern "C" fn xq_learn_retained(
    p: *mut c_void,
    token: u64,
    start: u32,
    len: u32,
) -> i32 {
    catch_unwind(AssertUnwindSafe(|| {
        p.cast::<Session>()
            .as_mut()
            .is_some_and(|s| s.learn_retained(token, start as usize, len as usize))
    }))
    .unwrap_or(false) as i32
}

#[no_mangle]
pub unsafe extern "C" fn xq_finish_learning(p: *mut c_void, token: u64) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        if let Some(session) = p.cast::<Session>().as_mut() {
            session.finish_learning(token);
        }
    }));
}

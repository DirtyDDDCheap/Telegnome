// Copyright 2020 - developers of the `grammers` project.
// Copyright 2021 - developers of the `tdlib-rs` project.
// Copyright 2024 - developers of the `tgt` project.
//
// Licensed under the Apache License, Version 2.0 <LICENSE-APACHE or
// https://www.apache.org/licenses/LICENSE-2.0> or the MIT license
// <LICENSE-MIT or https://opensource.org/licenses/MIT>, at your
// option. This file may not be copied, modified, or distributed
// except according to those terms.
use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_double, c_int};
use std::sync::OnceLock;

unsafe extern "C" {
    fn td_create_client_id() -> c_int;
    fn td_send(client_id: c_int, request: *const c_char);
    fn td_receive(timeout: c_double) -> *const c_char;
}

/// Answers in place of TdLib.
pub struct Backend {
    pub create_client: fn() -> i32,
    pub send: fn(i32, String),
    pub receive: fn(f64) -> Option<String>,
}

static BACKEND: OnceLock<Backend> = OnceLock::new();

/// Has to run before the first client is created: TdLib is never called after it.
pub fn use_backend(backend: Backend) {
    let _ = BACKEND.set(backend);
}

pub(crate) fn create_client() -> i32 {
    if let Some(backend) = BACKEND.get() {
        return (backend.create_client)();
    }
    unsafe { td_create_client_id() }
}

pub(crate) fn send(client_id: i32, request: String) {
    if let Some(backend) = BACKEND.get() {
        return (backend.send)(client_id, request);
    }
    let cstring = CString::new(request).unwrap();
    unsafe { td_send(client_id, cstring.as_ptr()) }
}

pub(crate) fn receive(timeout: f64) -> Option<String> {
    if let Some(backend) = BACKEND.get() {
        return (backend.receive)(timeout);
    }
    unsafe {
        td_receive(timeout)
            .as_ref()
            .map(|response| CStr::from_ptr(response).to_string_lossy().into_owned())
    }
}

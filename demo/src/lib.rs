//! A made-up account that answers in place of TDLib, for showing the app and for trying things
//! out. Nothing leaves the computer: no request reaches TDLib or the network.
//!
//! `world` takes the requests, `answers` and `actions` answer them. `lively` writes the busy
//! chats, `chats` the small ones, each of which has something rare in it. `rest` keeps the other
//! pages from showing errors.

mod actions;
mod answers;
mod chats;
mod client;
mod extras;
#[path = "../../src/bench/fixtures.rs"]
#[allow(dead_code)]
mod fixtures;
mod lively;
mod markup;
mod network;
mod rest;
mod world;

use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

pub(crate) use std::collections::HashMap;
pub(crate) use std::sync::Mutex;
pub(crate) use std::time::Duration;

pub(crate) use serde_json::{Value, json};
pub(crate) use tdlib_rs::enums::*;
pub(crate) use tdlib_rs::types as t;

pub(crate) use answers::*;
pub(crate) use chats::*;
pub(crate) use client::*;
pub(crate) use extras::*;
pub(crate) use network::*;
pub(crate) use world::*;

include!(concat!(env!("OUT_DIR"), "/assets.rs"));

const BIG_FOLDERS: i32 = 8;

pub struct Options {
    /// Where the pictures and the state of the account go.
    pub directory: PathBuf,
    /// 400 more chats and folders, as many as a real account has.
    pub is_big: bool,
}

struct Demo {
    options: Options,
    started: i32,
}

static DEMO: OnceLock<Demo> = OnceLock::new();

/// From here on every TDLib client is made up. Has to run before the first one is created.
pub fn start(options: Options) -> std::io::Result<()> {
    let files = options.directory.join("files");
    std::fs::create_dir_all(&files)?;
    for (name, bytes) in ASSETS {
        let path = files.join(name);
        if std::fs::metadata(&path).map_or(0, |it| it.len()) != bytes.len() as u64 {
            std::fs::write(path, bytes)?;
        }
    }
    let _ = DEMO.set(Demo {
        options,
        started: now(),
    });
    tdlib_rs::use_backend(tdlib_rs::Backend {
        create_client,
        send,
        receive,
    });
    Ok(())
}

pub(crate) fn directory() -> PathBuf {
    DEMO.get()
        .map(|demo| demo.options.directory.clone())
        .unwrap_or_else(std::env::temp_dir)
}

pub(crate) fn is_big() -> bool {
    DEMO.get().is_some_and(|demo| demo.options.is_big)
}

/// The path of a picture, video or song.
pub(crate) fn asset(name: &str) -> String {
    let path = directory().join("files").join(name);
    path.to_string_lossy().into_owned()
}

pub(crate) fn now() -> i32 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_secs() as i32)
}

/// The small chats have fixed dates; they move along, so that the last one is recent.
pub(crate) fn ago(date: i32) -> i32 {
    const LAST: i32 = 1798350000;
    DEMO.get().map_or(LAST, |demo| demo.started) - (LAST - date)
}

pub(crate) use fixtures as made_up;

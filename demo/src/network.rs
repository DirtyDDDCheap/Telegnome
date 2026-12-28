//! Files that are not there yet and arrive bit by bit.

use std::collections::HashSet;
use std::sync::atomic::{AtomicI32, Ordering};

use crate::*;

const PARTS: i64 = 8;
const CONNECTIONS: usize = 4;
const BYTES_PER_MS: i64 = 1200;

struct Wanted {
    file: i32,
    priority: i64,
    order: u64,
    client: i32,
    extra: Value,
    is_synchronous: bool,
}

#[derive(Default)]
struct Network {
    wanted: Vec<Wanted>,
    done: HashSet<i32>,
    order: u64,
    is_on: bool,
}

static NETWORK: Mutex<Option<Network>> = Mutex::new(None);
/// The files that Telegram still has, by their id: the name of the asset.
static REMOTE: Mutex<Option<HashMap<i32, String>>> = Mutex::new(None);
/// Where the files that are on the computer already lie, by their id.
static HERE: Mutex<Option<HashMap<i32, String>>> = Mutex::new(None);
static NEXT_FILE: AtomicI32 = AtomicI32::new(400_000);

fn network<R>(change: impl FnOnce(&mut Network) -> R) -> R {
    change(lock(&NETWORK).get_or_insert_with(Network::default))
}

pub(crate) fn is_remote(file: &Value) -> bool {
    let id = file.as_i64().unwrap_or_default() as i32;
    lock(&REMOTE)
        .as_ref()
        .is_some_and(|files| files.contains_key(&id))
}

/// A file that has to be downloaded first.
pub(crate) fn remote(name: &str) -> t::File {
    let id = NEXT_FILE.fetch_add(1, Ordering::Relaxed);
    lock(&REMOTE)
        .get_or_insert_with(HashMap::new)
        .insert(id, name.to_owned());
    state_of(id, None)
}

/// A file that is on the computer already.
pub(crate) fn local(path: String) -> t::File {
    let id = NEXT_FILE.fetch_add(1, Ordering::Relaxed);
    let mut file = t::File {
        id,
        ..Default::default()
    };
    remember(id, &path);
    finish(&mut file, path);
    file
}

pub(crate) fn remember(id: i32, path: &str) {
    lock(&HERE)
        .get_or_insert_with(HashMap::new)
        .insert(id, path.to_owned());
}

/// The file with this id, for a message that sends it again.
pub(crate) fn known(id: i32) -> t::File {
    let path = lock(&HERE)
        .as_ref()
        .and_then(|files| files.get(&id).cloned());
    let Some(path) = path else {
        let is_done = network(|network| network.done.contains(&id));
        return state_of(id, is_done.then_some(PARTS));
    };
    let mut file = t::File {
        id,
        ..Default::default()
    };
    finish(&mut file, path);
    file
}

fn finish(file: &mut t::File, path: String) {
    let size = std::fs::metadata(&path).map_or(1, |it| it.len() as i64);
    file.size = size;
    file.expected_size = size;
    file.local.path = path;
    file.local.is_downloading_completed = true;
    file.local.downloaded_size = size;
    file.remote.is_uploading_completed = true;
}

/// `downloaded` is how many parts of the file arrived, or nothing when nobody asked for it.
fn state_of(id: i32, downloaded: Option<i64>) -> t::File {
    let name = lock(&REMOTE)
        .as_ref()
        .and_then(|files| files.get(&id).cloned())
        .unwrap_or_default();
    let path = asset(&name);
    let mut file = t::File {
        id,
        ..Default::default()
    };
    file.local.can_be_downloaded = true;
    file.remote.is_uploading_completed = true;
    if downloaded == Some(PARTS) {
        finish(&mut file, path);
        return file;
    }
    file.size = std::fs::metadata(&path).map_or(1, |it| it.len() as i64);
    file.expected_size = file.size;
    file.local.is_downloading_active = downloaded.is_some();
    file.local.downloaded_size = file.size * downloaded.unwrap_or_default() / PARTS;
    file
}

fn described(id: i32, downloaded: Option<i64>) -> Value {
    let mut file = v(state_of(id, downloaded));
    file["@type"] = json!("file");
    file
}

fn tell_state(client: i32, id: i32, downloaded: i64) {
    let file = described(id, Some(downloaded));
    tell(client, json!({"@type":"updateFile","file":file}), None);
}

/// Like TDLib: the highest priority first, then what was asked for last.
pub(crate) fn download(client: i32, request: &Value) {
    let file = request["file_id"].as_i64().unwrap_or_default() as i32;
    let extra = &request["@extra"];
    if request["@type"] == "cancelDownloadFile" {
        let canceled = network(|network| {
            let at = network.wanted.iter().position(|it| it.file == file)?;
            Some(network.wanted.remove(at))
        });
        if let Some(wanted) = canceled.filter(|it| it.is_synchronous) {
            tell(wanted.client, err(400, "Canceled"), Some(&wanted.extra));
        }
        tell(client, ok(), Some(extra));
        return;
    }
    if network(|network| network.done.contains(&file)) {
        tell(client, described(file, Some(PARTS)), Some(extra));
        return;
    }
    let is_synchronous = request["synchronous"] == true;
    if !is_synchronous {
        tell(client, described(file, Some(0)), Some(extra));
    }
    let was_on = network(|network| {
        network.order += 1;
        network.wanted.push(Wanted {
            file,
            priority: request["priority"].as_i64().unwrap_or(1),
            order: network.order,
            client,
            extra: extra.clone(),
            is_synchronous,
        });
        std::mem::replace(&mut network.is_on, true)
    });
    if !was_on {
        for _ in 0..CONNECTIONS {
            std::thread::spawn(|| {
                loop {
                    fetch_next();
                }
            });
        }
    }
}

fn fetch_next() {
    let next = network(|network| {
        let at = (0..network.wanted.len())
            .max_by_key(|&at| (network.wanted[at].priority, network.wanted[at].order))?;
        Some(network.wanted.remove(at))
    });
    let Some(wanted) = next else {
        std::thread::sleep(Duration::from_millis(5));
        return;
    };
    let Wanted { file, client, .. } = wanted;
    let pause = 15 + state_of(file, None).size / BYTES_PER_MS / PARTS;
    for part in 1..PARTS {
        std::thread::sleep(Duration::from_millis(pause as u64));
        tell_state(client, file, part);
    }
    network(|network| network.done.insert(file));
    tell_state(client, file, PARTS);
    if wanted.is_synchronous {
        tell(client, described(file, Some(PARTS)), Some(&wanted.extra));
    }
}

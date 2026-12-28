//! Takes the requests of all clients and queues what they get back, in TDLib's order.

use std::collections::VecDeque;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Condvar, MutexGuard, PoisonError};

use crate::*;

#[derive(Default)]
struct World {
    clients: Vec<Client>,
    queue: VecDeque<Value>,
    requests: i64,
}

static WORLD: Mutex<Option<World>> = Mutex::new(None);
static NEWS: Condvar = Condvar::new();
/// The clients that have their parameters, and the requests that wait for them.
type Held = (Vec<i32>, Vec<(i32, String)>);
static HELD: Mutex<Held> = Mutex::new((Vec::new(), Vec::new()));

pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn world<R>(change: impl FnOnce(&mut World) -> R) -> R {
    change(lock(&WORLD).get_or_insert_with(World::default))
}

pub(crate) fn create_client() -> i32 {
    world(|world| {
        world.clients.push(Client::default());
        world.clients.len() as i32
    })
}

pub(crate) fn receive(timeout: f64) -> Option<String> {
    let mut world = lock(&WORLD);
    if world.as_ref().is_none_or(|world| world.queue.is_empty()) {
        world = NEWS
            .wait_timeout(world, Duration::from_secs_f64(timeout))
            .unwrap_or_else(PoisonError::into_inner)
            .0;
    }
    world.as_mut()?.queue.pop_front().map(|it| it.to_string())
}

/// Sends an update or, with the `@extra` of its request, an answer.
pub(crate) fn tell(client: i32, mut value: Value, extra: Option<&Value>) {
    if let Some(extra) = extra {
        value["@extra"] = extra.clone();
    }
    value["@client_id"] = json!(client);
    world(|world| world.queue.push_back(value));
    NEWS.notify_all();
}

/// Changes an account from another thread, after a while.
pub(crate) fn later(
    client: i32,
    milliseconds: u64,
    change: impl FnOnce(&mut Client) -> Vec<Value> + Send + 'static,
) {
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(milliseconds));
        let updates = world(|world| {
            let account = world.clients.get_mut(client as usize - 1);
            account.map(change).unwrap_or_default()
        });
        for update in updates {
            tell(client, update, None);
        }
    });
}

pub(crate) fn send(client: i32, request: String) {
    let Ok(request_value) = serde_json::from_str::<Value>(&request) else {
        return;
    };
    let kind = request_value["@type"].as_str().unwrap_or_default();
    match kind {
        // The real TDLib answers options only once it has its parameters.
        "setOption" if !lock(&HELD).0.contains(&client) => {
            lock(&HELD).1.push((client, request));
        }
        "setTdlibParameters" => {
            answer(client, &request_value);
            let ready: Vec<(i32, String)> = {
                let mut held = lock(&HELD);
                held.0.push(client);
                let (mine, others) = std::mem::take(&mut held.1)
                    .into_iter()
                    .partition(|(id, _)| *id == client);
                held.1 = others;
                mine
            };
            for (client, request) in ready {
                send(client, request);
            }
        }
        "downloadFile" | "cancelDownloadFile" if is_remote(&request_value["file_id"]) => {
            download(client, &request_value);
        }
        // Older messages come from Telegram, which takes a while.
        "getChatHistory" => match lively::wait_for_history(&request_value) {
            Some(milliseconds) => {
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_millis(milliseconds));
                    lively::arrived(&request_value);
                    answer(client, &request_value);
                });
            }
            None => answer(client, &request_value),
        },
        _ => answer(client, &request_value),
    }
}

fn answer(client: i32, request: &Value) {
    world(|world| {
        let extra = &request["@extra"];
        let mut out = Vec::new();
        let mut late = Vec::new();
        world.requests += 1;
        let number = world.requests;
        let mut answer = match world.clients.get_mut(client as usize - 1) {
            None => err(400, "Invalid TDLib instance specified"),
            Some(account) => {
                if !account.started {
                    account.started = true;
                    account.id = client;
                    account.state = json!({"@type":"authorizationStateWaitTdlibParameters"});
                    out.push(auth(account.state.clone()));
                }
                let kind = request["@type"].as_str().unwrap_or_default();
                // Something that the account can't do must not take the app with it.
                catch_unwind(AssertUnwindSafe(|| {
                    actions::handle(account, kind, request, &mut late, number).unwrap_or_else(
                        || handle(account, kind, request, &mut out, &mut late, number),
                    )
                }))
                .unwrap_or_else(|_| err(500, "The demo account can't do that"))
            }
        };
        if !answer.is_null() {
            answer["@extra"] = extra.clone();
            out.push(answer);
        }
        out.extend(late);
        for mut value in out {
            value["@client_id"] = json!(client);
            world.queue.push_back(value);
        }
    });
    NEWS.notify_all();
}

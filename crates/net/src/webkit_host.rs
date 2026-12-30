//! Linux browser host. GTK owns its own process and main loop.

use std::{
    collections::HashMap,
    io::{BufRead, BufReader, Write},
    path::PathBuf,
    process::{Command as Process, Stdio},
    sync::{
        Arc, Mutex,
        mpsc::{Receiver, RecvTimeoutError, Sender},
    },
    time::{Duration, Instant},
};

use serde_json::{Value, json};

use crate::{Command, Event, Response, fetch_script};

pub const BRIDGE_JS: &str = include_str!("bridge.js");
const HOST: &str = include_str!("webkit_host.py");
const REALTIME: &str = include_str!("realtime.js");
const CALL: &str = include_str!("call.js");
type Reply = Sender<Result<Response, String>>;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(25);
const MAX_PENDING: usize = 64;

struct Pending {
    deadline: Instant,
    reply: Reply,
}

fn expire(pending: &mut HashMap<u64, Pending>, now: Instant) {
    pending.retain(|_, request| {
        if now < request.deadline {
            return true;
        }
        let _ = request
            .reply
            .send(Err("WebKitGTK request timed out".into()));
        false
    });
}

fn ig_id(value: &Value) -> Option<String> {
    value
        .as_str()
        .filter(|s| !s.is_empty() && s.len() <= 64 && s.bytes().all(|b| b.is_ascii_digit()))
        .map(str::to_owned)
}

fn realtime_event(msg: &Value) -> Option<Event> {
    match msg["type"].as_str()? {
        "rt" => Some(Event::Realtime),
        "msg" => Some(Event::NewMessage {
            thread: ig_id(&msg["thread"])?,
        }),
        "typing" => Some(Event::Typing {
            thread: ig_id(&msg["thread"])?,
            sender: ig_id(&msg["sender"])?,
            on: msg["on"].as_bool()?,
        }),
        "presence" => Some(Event::Presence(
            msg["people"]
                .as_array()?
                .iter()
                .take(256)
                .filter_map(|p| {
                    Some((
                        ig_id(&p[0])?,
                        p[1].as_bool()?,
                        p[2].as_i64().unwrap_or_default(),
                    ))
                })
                .collect(),
        )),
        _ => None,
    }
}

pub fn run(
    profile: PathBuf,
    rx: Receiver<Command>,
    ready: Sender<u32>,
    event: Box<dyn Fn(Event) + Send>,
) {
    let _ = ready.send(0);
    let bridge = BRIDGE_JS
        .replace("window.chrome.webview.postMessage(m)", "window.webkit.messageHandlers.taqueria.postMessage(m)")
        .replace("const r = await fetch(path,", "const url = new URL(path, location.href); if (url.origin !== location.origin) throw new Error('Cross-origin request refused'); const r = await fetch(url,")
        .replace("credentials: \"include\"", "credentials: \"include\", redirect: \"error\", signal: AbortSignal.timeout(20000)");
    let mut child = match Process::new("python3")
        .args(["-u", "-c", HOST])
        .arg(profile)
        .arg(bridge)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
    {
        Ok(child) => child,
        Err(e) => {
            return event(Event::Failed(format!(
                "Could not start Python for WebKitGTK: {e}"
            )));
        }
    };
    let mut input = child.stdin.take().unwrap();
    let output = child.stdout.take().unwrap();
    let pending = Arc::new(Mutex::new(HashMap::<u64, Pending>::new()));
    let replies = Arc::clone(&pending);
    let reader = std::thread::spawn(move || {
        for line in BufReader::new(output).lines().map_while(Result::ok) {
            let Ok(msg) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            let user = || msg["user"].as_str().map(str::to_owned);
            match msg["type"].as_str() {
                Some("ready") => {
                    let user_id = user();
                    if user_id.is_none() {
                        crate::health::signed_out();
                    }
                    event(Event::Ready { user_id });
                }
                Some("logged_in") => {
                    if let Some(user_id) = user() {
                        event(Event::LoggedIn { user_id });
                    }
                }
                Some("login_shown") => event(Event::LoginShown),
                Some("login_closed") => event(Event::LoginClosed),
                Some("call") => {
                    if let Some(update) = crate::call_event::call_event(&msg) {
                        event(Event::Call(update));
                    }
                }
                Some("rt-open") => crate::watch::set_socket(true),
                Some("rt-closed") => crate::watch::set_socket(false),
                Some("rt" | "msg" | "typing" | "presence") => {
                    if let Some(update) = realtime_event(&msg) {
                        event(update);
                    }
                }
                Some("failed") => event(Event::Failed(
                    msg["message"].as_str().unwrap_or("WebKitGTK failed").into(),
                )),
                Some(kind @ ("response" | "error")) => {
                    if let Some(request) = msg["id"]
                        .as_u64()
                        .and_then(|id| replies.lock().unwrap().remove(&id))
                    {
                        let result = if kind == "response" {
                            Ok(Response {
                                status: msg["status"]
                                    .as_u64()
                                    .and_then(|x| x.try_into().ok())
                                    .unwrap_or(0),
                                body: msg["body"].as_str().unwrap_or_default().into(),
                            })
                        } else {
                            Err(msg["message"]
                                .as_str()
                                .unwrap_or("WebKitGTK request failed")
                                .into())
                        };
                        let _ = request.reply.send(result);
                    }
                }
                _ => {}
            }
        }
        crate::watch::set_socket(false);
        for (_, request) in replies.lock().unwrap().drain() {
            let _ = request.reply.send(Err("WebKitGTK stopped".into()));
        }
    });
    let mut id = 0;
    loop {
        expire(&mut pending.lock().unwrap(), Instant::now());
        let message = match rx.recv_timeout(Duration::from_millis(200)) {
            Ok(Command::Request {
                method,
                path,
                body,
                headers,
                reply,
            }) => {
                let mut in_flight = pending.lock().unwrap();
                if in_flight.len() >= MAX_PENDING {
                    let _ = reply.send(Err("Too many WebKitGTK requests are in flight".into()));
                    continue;
                }
                id += 1;
                let script = fetch_script(id, method, &path, body.as_deref(), &headers);
                in_flight.insert(
                    id,
                    Pending {
                        deadline: Instant::now() + REQUEST_TIMEOUT,
                        reply,
                    },
                );
                json!({"type": "request", "id": id, "script": script, "bootstrap_read": method == crate::Method::Get})
            }
            Ok(Command::ShowLogin) => json!({"type": "login"}),
            Ok(Command::EnableCalls) => json!({"type": "enable_calls", "script": CALL}),
            Ok(Command::CallOpen { url, start }) => {
                let devices: Value =
                    serde_json::from_str(&crate::CALL_DEVICES.lock().unwrap()).unwrap_or_default();
                json!({"type": "call_open", "url": url, "start": start, "devices": devices})
            }
            Ok(Command::CallCmd(cmd)) => json!({"type": "call_command", "command": cmd}),
            Ok(Command::CallClose) => json!({"type": "call_close"}),
            Ok(Command::CallAnswer(join)) => {
                let devices: Value =
                    serde_json::from_str(&crate::CALL_DEVICES.lock().unwrap()).unwrap_or_default();
                json!({"type": "call_answer", "join": join, "devices": devices})
            }
            Ok(Command::EnableRealtime) => json!({"type": "enable_realtime", "script": REALTIME}),
            Ok(Command::Typing { thread, on }) => {
                json!({"type": "typing", "thread": thread, "on": on})
            }
            Ok(Command::Shutdown) | Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) if matches!(child.try_wait(), Ok(Some(_))) => break,
            _ => continue,
        };
        if writeln!(input, "{message}").is_err() {
            break;
        }
    }
    // EOF asks GTK to exit, giving the cookie store a chance to flush.
    drop(input);
    for _ in 0..40 {
        if matches!(child.try_wait(), Ok(Some(_))) {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let _ = child.kill();
    let _ = child.wait();
    let _ = reader.join();
    for (_, request) in pending.lock().unwrap().drain() {
        let _ = request.reply.send(Err("WebKitGTK stopped".into()));
    }
}

pub fn wake(_: u32) {}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn realtime_only_accepts_bounded_instagram_ids_and_known_events() {
        assert!(
            matches!(realtime_event(&json!({"type":"msg", "thread":"123"})), Some(Event::NewMessage { thread }) if thread == "123")
        );
        assert!(realtime_event(&json!({"type":"msg", "thread":"not a thread"})).is_none());
        assert!(
            realtime_event(&json!({"type":"typing", "thread":"123", "sender":"456", "on":"true"}))
                .is_none()
        );
        assert!(
            realtime_event(&json!({"type":"call", "open":"https://www.instagram.com/call/"}))
                .is_none()
        );
    }

    #[test]
    fn abandoned_browser_requests_expire_without_touching_live_requests() {
        let now = Instant::now();
        let (old, expired) = mpsc::channel();
        let (new, live) = mpsc::channel();
        let mut pending = HashMap::from([
            (
                1,
                Pending {
                    deadline: now,
                    reply: old,
                },
            ),
            (
                2,
                Pending {
                    deadline: now + REQUEST_TIMEOUT,
                    reply: new,
                },
            ),
        ]);
        expire(&mut pending, now);
        assert_eq!(
            expired.try_recv().unwrap().unwrap_err(),
            "WebKitGTK request timed out"
        );
        assert!(pending.contains_key(&2));
        assert!(matches!(live.try_recv(), Err(mpsc::TryRecvError::Empty)));
    }
}

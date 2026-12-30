//! Call hotkeys through the desktop's GlobalShortcuts portal. No input interception.

use std::{
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicU32, Ordering::Relaxed},
    },
    time::Duration,
};

use ashpd::desktop::{
    CreateSessionOptions,
    global_shortcuts::{BindShortcutsOptions, GlobalShortcuts, NewShortcut},
};
use smol::{
    channel::{Receiver, Sender},
    future::race,
    stream::StreamExt as _,
};

pub enum Hotkey {
    Mute,
    Talk(bool),
}

const PORTAL_PTT: u32 = 1;
pub static PTT_KEY: AtomicU32 = AtomicU32::new(0);
type Listener = Arc<dyn Fn(Hotkey) + Send + Sync>;
static LISTENER: OnceLock<Listener> = OnceLock::new();
static ACTIVE: Mutex<Option<Sender<()>>> = Mutex::new(None);

pub fn start(callback: impl Fn(Hotkey) + Send + Sync + 'static) {
    let _ = LISTENER.set(Arc::new(callback));
}

pub fn set_active(on: bool) {
    let mut active = ACTIVE.lock().unwrap();
    if !on {
        active.take();
        return;
    }
    if active.is_some() {
        return;
    }
    let Some(callback) = LISTENER.get().cloned() else {
        return;
    };
    let (cancel, stopped) = smol::channel::bounded::<()>(1);
    if std::thread::Builder::new()
        .name("taqueria-shortcuts".into())
        .spawn(move || smol::block_on(run(stopped, callback)))
        .is_ok()
    {
        *active = Some(cancel);
    }
}

async fn run(stopped: Receiver<()>, callback: Listener) {
    let open = async {
        let portal = GlobalShortcuts::new().await.ok()?;
        let session = portal
            .create_session(CreateSessionOptions::default())
            .await
            .ok()?;
        Some((portal, session))
    };
    let Some((portal, session)) = race(open, async {
        race(
            async {
                let _ = stopped.recv().await;
            },
            async {
                smol::Timer::after(Duration::from_secs(5)).await;
            },
        )
        .await;
        None
    })
    .await
    else {
        return;
    };
    let configured = async {
        let mut bindings = vec![
            NewShortcut::new("call-mute", "Mute or unmute Taqueria call")
                .preferred_trigger("CTRL+SHIFT+m"),
        ];
        if PTT_KEY.load(Relaxed) == PORTAL_PTT {
            bindings.push(
                NewShortcut::new("call-talk", "Hold to talk in Taqueria call")
                    .preferred_trigger("CTRL+SHIFT+space"),
            );
        }
        let request = portal
            .bind_shortcuts(&session, &bindings, None, BindShortcutsOptions::default())
            .await
            .ok()?;
        let response = request.response().ok()?;
        Some((
            response.shortcuts().iter().any(|s| s.id() == "call-mute"),
            response.shortcuts().iter().any(|s| s.id() == "call-talk"),
        ))
    };
    let bindings = race(configured, async {
        let _ = stopped.recv().await;
        None
    })
    .await;
    if let Some((mute, talk)) = bindings {
        if let Ok(path) = serde_json::to_value(&session) {
            if let Some(path) = path.as_str() {
                race(
                    listen(&portal, path, mute, talk, &callback, &stopped),
                    async {
                        let _ = stopped.recv().await;
                    },
                )
                .await;
            }
        }
    }
    race(
        async {
            let _ = session.close().await;
        },
        async {
            smol::Timer::after(Duration::from_secs(3)).await;
        },
    )
    .await;
}

async fn listen(
    portal: &GlobalShortcuts,
    path: &str,
    mute: bool,
    talk: bool,
    callback: &Listener,
    stopped: &Receiver<()>,
) {
    let (Ok(mut down), Ok(mut up)) = (
        portal.receive_activated().await,
        portal.receive_deactivated().await,
    ) else {
        return;
    };
    if talk && !stopped.is_closed() {
        callback(Hotkey::Talk(false));
    }
    let press = async {
        while let Some(event) = down.next().await {
            if stopped.is_closed() || event.session_handle().as_str() != path {
                continue;
            }
            match event.shortcut_id() {
                "call-mute" if mute => callback(Hotkey::Mute),
                "call-talk" if talk => callback(Hotkey::Talk(true)),
                _ => {}
            }
        }
    };
    let release = async {
        while let Some(event) = up.next().await {
            if !stopped.is_closed()
                && talk
                && event.session_handle().as_str() == path
                && event.shortcut_id() == "call-talk"
            {
                callback(Hotkey::Talk(false));
            }
        }
    };
    race(press, release).await;
    if talk && !stopped.is_closed() {
        callback(Hotkey::Talk(false));
    }
}

/// Wayland delegates shortcut selection to the compositor during the next call.
pub fn capture() -> Option<u32> {
    smol::block_on(race(
        async { GlobalShortcuts::new().await.ok().map(|_| PORTAL_PTT) },
        async {
            smol::Timer::after(Duration::from_secs(3)).await;
            None
        },
    ))
}

pub fn key_name(key: u32) -> String {
    if key == PORTAL_PTT {
        "the desktop push-to-talk shortcut"
    } else {
        "Unavailable"
    }
    .into()
}

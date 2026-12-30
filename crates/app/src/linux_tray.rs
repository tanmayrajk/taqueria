//! StatusNotifierItem integration for the opt-in Linux Classic/Ink shell.

use std::{
    sync::atomic::{AtomicBool, Ordering::Relaxed},
    time::Duration,
};

use ksni::TrayMethods as _;

static AVAILABLE: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy)]
enum Action {
    Open,
    Go(usize),
    Quit,
}

struct Tray {
    actions: async_channel::Sender<Action>,
    unread: u32,
    icons: Vec<ksni::Icon>,
}

impl ksni::Tray for Tray {
    fn id(&self) -> String {
        "taqueria".into()
    }
    fn title(&self) -> String {
        if self.unread == 0 {
            "Taqueria".into()
        } else {
            format!("Taqueria — {} unread conversations", self.unread)
        }
    }
    fn icon_name(&self) -> String {
        "taqueria".into()
    }
    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        self.icons.clone()
    }
    fn overlay_icon_name(&self) -> String {
        if self.unread == 0 {
            String::new()
        } else {
            "mail-unread".into()
        }
    }
    fn activate(&mut self, _: i32, _: i32, _: Option<String>) {
        let _ = self.actions.try_send(Action::Open);
    }
    fn tray_available(&self) {
        AVAILABLE.store(true, Relaxed);
    }
    fn tray_unavailable(&self, _: ksni::Error) -> bool {
        AVAILABLE.store(false, Relaxed);
        true
    }
    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        fn item(label: &str, action: Action) -> ksni::MenuItem<Tray> {
            ksni::menu::StandardItem {
                label: label.into(),
                activate: Box::new(move |tray: &mut Tray, _| {
                    let _ = tray.actions.try_send(action);
                }),
                ..Default::default()
            }
            .into()
        }
        vec![
            item("Open Taqueria", Action::Open),
            item("Home", Action::Go(1)),
            item("Messages", Action::Go(2)),
            item("Notifications", Action::Go(3)),
            item("New message", Action::Go(4)),
            ksni::MenuItem::Separator,
            item("Quit", Action::Quit),
        ]
    }
}

pub fn available() -> bool {
    AVAILABLE.load(Relaxed)
}

fn icons() -> Vec<ksni::Icon> {
    let Ok(image) = image::load_from_memory(include_bytes!("../../../assets/brand/logo.png"))
    else {
        return vec![];
    };
    [24, 48]
        .into_iter()
        .map(|side| {
            let image = image.thumbnail(side, side).to_rgba8();
            let (width, height) = (image.width() as i32, image.height() as i32);
            let mut data = image.into_raw();
            // StatusNotifierItem expects network-order ARGB, rather than the PNG's RGBA.
            data.chunks_exact_mut(4)
                .for_each(|pixel| pixel.rotate_right(1));
            ksni::Icon {
                width,
                height,
                data,
            }
        })
        .collect()
}

pub fn start(cx: &mut gpui_kit::App) {
    let (actions, recv) = async_channel::bounded(16);
    let _ = std::thread::Builder::new()
        .name("taqueria-tray".into())
        .spawn(move || {
            smol::block_on(async move {
                let Ok(handle) = (Tray {
                    actions,
                    unread: 0,
                    icons: icons(),
                })
                .spawn()
                .await
                else {
                    return;
                };
                AVAILABLE.store(true, Relaxed);
                let mut last = 0;
                while !handle.is_stopped() {
                    smol::Timer::after(Duration::from_secs(1)).await;
                    let count = net::taskbar::unread();
                    if count != last {
                        if handle.update(|tray| tray.unread = count).await.is_none() {
                            break;
                        }
                        last = count;
                    }
                }
                AVAILABLE.store(false, Relaxed);
            });
        });
    cx.spawn(async move |cx| {
        while let Ok(action) = recv.recv().await {
            cx.update(|cx| match action {
                Action::Open => crate::classic::shell::bring_to_front(cx),
                Action::Go(target) => {
                    crate::nav::jump(cx, target);
                    crate::classic::shell::bring_to_front(cx);
                }
                Action::Quit => {
                    for w in cx.windows() {
                        let _ = w.update(cx, |_, window, _| crate::save_bounds(window));
                    }
                    cx.quit();
                }
            });
        }
    })
    .detach();
}

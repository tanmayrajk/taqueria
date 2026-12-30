// Release builds are GUI-subsystem: no console window.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod anim;
mod budget;
mod call;
mod classic;
mod data;
#[cfg(feature = "demo")]
mod demo;
/// Public builds: no demo mode at all, just the answer "off".
#[cfg(not(feature = "demo"))]
mod demo {
    pub fn on() -> bool {
        false
    }
    pub fn sample(_seed: u64, _w: u32, _h: u32) -> Option<image::DynamicImage> {
        None
    }
}
mod images;
mod ink;
mod live;
#[cfg(all(target_os = "linux", feature = "linux-feed"))]
mod linux_feed;
#[cfg(all(target_os = "linux", feature = "linux-feed"))]
mod linux_tray;
mod media;
mod nav;
mod presence;
mod settings;

use std::sync::Arc;

use gpui_kit::{
    App, AppContext as _, AssetSource, InteractiveElement as _, ParentElement as _, Styled as _, Bounds, Context, Entity, IntoElement, Render, Result, SharedString,
    TitlebarOptions, WeakEntity, Window, WindowBackgroundAppearance, WindowBounds, WindowOptions, px, size,
};

use crate::data::{Data, Users};
use crate::settings::Interface;

/// The window's root: builds exactly one interface and swaps it live (250 MB cap: never both).
pub struct Root {
    ui: Ui,
}

enum Ui {
    Classic(Entity<classic::shell::AppView>),
    New(Entity<ink::Shell>),
}

struct RootHandle(WeakEntity<Root>, gpui_kit::AnyWindowHandle);
impl gpui_kit::Global for RootHandle {}

impl Root {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let me = cx.entity().downgrade();
        cx.set_global(RootHandle(me, window.window_handle()));
        // Fresh installs start on the new interface; someone updating gets asked once (the new
        // interface shows the choice), and until they answer the new one is what they see.
        let (choice, ask) = match settings::interface() {
            Some(i) => (i, false),
            None if settings::existing_user() => (Interface::New, true),
            None => {
                settings::set_interface(Interface::New);
                (Interface::New, false)
            }
        };
        Self { ui: Self::build(choice, ask, window, cx) }
    }

    fn build(i: Interface, ask: bool, window: &mut Window, cx: &mut Context<Self>) -> Ui {
        match i {
            Interface::Classic => {
                ui::ink::theme::set_hosting(false);
                set_appearance(*cx.global::<ui::Appearance>(), cx);
                // Classic's surfaces are all solid.
                ink::effect::apply(ui::ink::theme::Effect::Solid, window, cx);
                Ui::Classic(cx.new(|cx| classic::shell::AppView::new(window, cx)))
            }
            Interface::New => {
                ui::ink::theme::set_hosting(true);
                set_appearance(*cx.global::<ui::Appearance>(), cx);
                ink::effect::apply(ui::ink::theme::spec().effect, window, cx);
                Ui::New(cx.new(|cx| ink::Shell::new(ask, window, cx)))
            }
        }
    }
}

impl Render for Root {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let view = match &self.ui {
            Ui::Classic(v) => v.clone().into_any_element(),
            Ui::New(v) => v.clone().into_any_element(),
        };
        // Every key passes here first. If focus is on something that's gone (the page it was on
        // was swapped away), no shortcut would hear the key: give focus back to the page and
        // replay the key there, so shortcuts work whatever had focus.
        gpui_kit::div()
            .size_full()
            .capture_key_down(cx.listener(|this, e: &gpui_kit::KeyDownEvent, window, cx| {
                let lost = match &this.ui {
                    Ui::Classic(v) => v.read(cx).focus_lost(window, cx).then(|| v.read(cx).page_focus()),
                    Ui::New(v) => v.read(cx).focus_lost(window, cx).then(|| v.read(cx).page_focus(cx)),
                };
                if let Some(fh) = lost {
                    window.focus(&fh, cx);
                    cx.stop_propagation();
                    let ks = e.keystroke.clone();
                    window.defer(cx, move |window, cx| {
                        window.dispatch_keystroke(ks, cx);
                    });
                }
            }))
            .child(view)
    }
}

/// Switch interface now (Settings, More, Ctrl K, the one-time choice). Saved, no restart: the old
/// tree is dropped first, then the other one is built over the same data.
pub fn switch_interface(i: Interface, cx: &mut App) {
    settings::set_interface(i);
    let Some((root, window)) = cx.try_global::<RootHandle>().and_then(|r| Some((r.0.upgrade()?, r.1))) else { return };
    cx.defer(move |cx| {
        let _ = window.update(cx, |_, window, cx| {
            root.update(cx, |r, cx| {
                let same = matches!((&r.ui, i), (Ui::Classic(_), Interface::Classic) | (Ui::New(_), Interface::New));
                if !same {
                    // Placeholder first, so the old interface is released before the new one exists.
                    r.ui = Ui::New(cx.new(|cx| ink::Shell::blank(cx)));
                    r.ui = Root::build(i, false, window, cx);
                    cx.notify();
                }
            })
        });
    });
}

/// The window effect or the mode changed: put the new interface's effect behind the window again.
pub fn reapply_effect(cx: &mut App) {
    let Some(window) = cx.try_global::<RootHandle>().map(|r| r.1) else { return };
    cx.defer(move |cx| drop(window.update(cx, |_, window, cx| ink::effect::apply(ui::ink::theme::spec().effect, window, cx))));
}

/// Lumen icons/fonts/emoji first, then gpui-kit's component icons.
struct Assets;
impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<std::borrow::Cow<'static, [u8]>>> {
        match ui::assets::LumenAssets.load(path)? {
            Some(b) => Ok(Some(b)),
            None => gpui_kit::assets::Assets.load(path),
        }
    }
    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut v = ui::assets::LumenAssets.list(path)?;
        v.extend(gpui_kit::assets::Assets.list(path)?);
        Ok(v)
    }
}

/// Start the platform web host (in parallel with the first frame) and the live data source.
fn start_live() -> live::InstagramDataSource {
    use std::sync::atomic::{AtomicBool, Ordering};
    static NET: std::sync::OnceLock<net::Net> = std::sync::OnceLock::new();
    // Ready can arrive before NET is set; remember it so login still opens.
    static WANTS_LOGIN: AtomicBool = AtomicBool::new(false);
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(mock::NOW, |d| d.as_secs() as i64);
    mock::set_now(now);
    mock::set_utc_offset(net::local_utc_offset());
    let net = net::Net::start(settings::profile_dir(net::Net::default_profile_dir(), &settings::account()), |event| {
        if let net::Event::NewMessage { thread } = &event {
            eprintln!("[rt] message {:?}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() % 100_000).unwrap_or(0));
            return net::watch::new_message(thread);
        }
        if event == net::Event::Realtime {
            eprintln!("[rt] poke {:?}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() % 100_000).unwrap_or(0));
            return net::watch::poke_all();
        }
        if let net::Event::Call(e) = event {
            return crate::call::push(e);
        }
        if matches!(event, net::Event::Typing { .. } | net::Event::Presence(_)) {
            return crate::presence::push(event);
        }
        eprintln!("[net] {event:?}");
        if let net::Event::LoggedIn { .. } = event {
            net::health::logged_in();
        }
        // No session yet: Instagram's own login page, once.
        if event == (net::Event::Ready { user_id: None }) {
            match NET.get() {
                Some(net) => net.show_login(),
                None => WANTS_LOGIN.store(true, Ordering::SeqCst),
            }
        }
    });
    #[cfg(target_os = "linux")]
    {
        if std::env::args().any(|arg| arg == "--experimental-calls") {
            net.enable_calls();
        }
        net.enable_realtime();
    }
    let _ = NET.set(net.clone());
    if WANTS_LOGIN.load(Ordering::SeqCst) {
        net.show_login();
    }
    live::InstagramDataSource::new(Arc::new(net::api::Client::new(net)))
}

/// Remember the window's place for the next launch (its restored size when maximized).
fn save_bounds(window: &gpui_kit::Window) {
    let (b, max) = match window.window_bounds() {
        WindowBounds::Windowed(b) => (b, false),
        WindowBounds::Maximized(b) | WindowBounds::Fullscreen(b) => (b, true),
    };
    settings::save_window_bounds([b.origin.x.as_f32(), b.origin.y.as_f32(), b.size.width.as_f32(), b.size.height.as_f32()], max);
}

#[cfg(target_os = "linux")]
fn linux_keep_in_tray(window: &Window, cx: &mut App) -> bool {
    #[cfg(feature = "linux-feed")]
    if linux_tray::available() && settings::tray() {
        media::pause(cx);
        window.minimize_window();
        return true;
    }
    let _ = (window, cx);
    false
}

/// Wayland compositors without server-side decorations need in-app window controls.
#[cfg(target_os = "linux")]
fn linux_caption_controls(window: &Window) -> impl IntoElement {
    use gpui_kit::{Decorations, div, prelude::FluentBuilder as _};
    let controls = window.window_controls();
    let maximized = window.is_maximized();
    div().flex().items_center().gap(px(4.)).when(
        matches!(window.window_decorations(), Decorations::Client { .. }),
        |row| {
            use gpui_kit::StatefulInteractiveElement as _;
            let button = |id, label, mark| {
                div().id(id).role(gpui_kit::Role::Button).aria_label(label).w(px(32.)).h_full()
                    .flex().items_center().justify_center().child(mark)
            };
            row.when(controls.minimize, |row| {
                row.child(button("linux-min", "Minimize", "−").on_click(|_, window, _| window.minimize_window()))
            }).when(controls.maximize, |row| {
                row.child(button("linux-max", if maximized { "Restore" } else { "Maximize" }, "□")
                    .on_click(|_, window, _| window.zoom_window()))
            }).child(button("linux-close", "Close", "×").on_click(|_, window, cx| {
                save_bounds(window);
                if !linux_keep_in_tray(window, cx) { window.remove_window(); }
            }))
        },
    )
}

/// Tray icon: Open brings the window back, Quit exits.
#[cfg(windows)]
fn start_tray(cx: &mut gpui_kit::App) {
    net::taskbar::GAME_MODE.store(settings::game_mode(), std::sync::atomic::Ordering::Relaxed);
    std::thread::spawn(|| {
        if let Err(e) = net::taskbar::set_jump_list() {
            eprintln!("[jump list] {e}");
        }
    });
    use std::sync::{Arc, Mutex};
    #[derive(Default)]
    struct Mail {
        events: Vec<net::tray::TrayEvent>,
        waker: Option<std::task::Waker>,
    }
    let mail: Arc<Mutex<Mail>> = Arc::default();
    let m = mail.clone();
    net::tray::start(net::APP_NAME, move |e| {
        let mut m = m.lock().unwrap();
        m.events.push(e);
        if let Some(w) = m.waker.take() {
            w.wake();
        }
    });
    cx.spawn(async move |cx| loop {
        let events = std::future::poll_fn(|c| {
            let mut m = mail.lock().unwrap();
            if m.events.is_empty() {
                m.waker = Some(c.waker().clone());
                std::task::Poll::Pending
            } else {
                std::task::Poll::Ready(std::mem::take(&mut m.events))
            }
        })
        .await;
        for e in events {
            match e {
                net::tray::TrayEvent::Open => net::tray::show_main_window(),
                net::tray::TrayEvent::Go(target) => cx.update(|cx| nav::jump(cx, target)),
                net::tray::TrayEvent::Quit => cx.update(|cx| {
                    for w in cx.windows() {
                        let _ = w.update(cx, |_, window, _| save_bounds(window));
                    }
                    cx.quit()
                }),
            }
        }
    })
    .detach();
}

/// Re-read the desktop appearance and rebuild the theme from the saved choices.
pub fn apply_appearance(cx: &mut App) {
    #[cfg(target_os = "linux")]
    motion::set_reduced_motion(cx.reduce_motion() || net::accent::reduced_motion());
    let mut a = *cx.global::<ui::Appearance>();
    a.system_dark = net::accent::system_dark();
    a.windows_accent = net::accent::windows_accent().unwrap_or(a.windows_accent);
    // The new interface's Windows accent crossfades to the new colour.
    if ui::ink::theme::set_windows_accent(a.windows_accent) && ui::ink::theme::spec().accent == ui::ink::theme::Accent::Windows {
        ui::ink::theme::set_spec(ui::ink::theme::spec(), true);
    }
    set_appearance(a, cx);
}

pub fn set_appearance(a: ui::Appearance, cx: &mut App) {
    cx.set_global(a);
    // While the new interface hosts classic's screens, they draw with its generated theme.
    let t = if ui::ink::theme::hosting() { ui::ink::ink().classic() } else { a.theme() };
    net::tray::set_dark_frame(t.mode == ui::Mode::Dark);
    cx.set_global(t);
    cx.refresh_windows();
}

/// The desktop tells us on a worker thread when its appearance changes: flag it and wake a task
/// on the main thread that rebuilds the theme.
fn watch_system(cx: &mut App) {
    #[derive(Default)]
    struct Flag {
        dirty: bool,
        waker: Option<std::task::Waker>,
    }
    let flag: Arc<std::sync::Mutex<Flag>> = Arc::default();
    let f = flag.clone();
    net::accent::watch(move || {
        let mut f = f.lock().unwrap();
        f.dirty = true;
        if let Some(w) = f.waker.take() {
            w.wake();
        }
    });
    cx.spawn(async move |cx| loop {
        std::future::poll_fn(|c| {
            let mut f = flag.lock().unwrap();
            if std::mem::take(&mut f.dirty) {
                std::task::Poll::Ready(())
            } else {
                f.waker = Some(c.waker().clone());
                std::task::Poll::Pending
            }
        })
        .await;
        cx.update(apply_appearance);
    })
    .detach();
}

#[cfg(target_os = "linux")]
fn linux_shared_shell() -> bool {
    cfg!(feature = "linux-feed") && std::env::args().any(|arg| arg == "--shared-shell")
}

fn main() {
    #[cfg(target_os = "linux")]
    match std::env::args().nth(1).as_deref() {
        Some("--version") => {
            println!("taqueria {}", env!("CARGO_PKG_VERSION"));
            return;
        }
        Some("--help" | "-h") => {
            println!("Taqueria {}\n  (no flags)                        Read-only Instagram preview\n  --enable-actions                   Enable writes in the preview\n  --shared-shell --enable-actions    Run the Windows-style Classic/Ink interface\n  --experimental-calls               Add the experimental call bridge to the shared shell\n  --demo                             Offline demo, if enabled at build time", env!("CARGO_PKG_VERSION"));
            return;
        }
        _ => {}
    }
    #[cfg(all(target_os = "linux", not(feature = "demo")))]
    if std::env::args().any(|arg| arg == "--demo") {
        eprintln!("This build does not contain the offline demo. Rebuild with --features demo.");
        std::process::exit(2);
    }
    #[cfg(all(target_os = "linux", feature = "linux-feed"))]
    if !demo::on() {
        if !linux_shared_shell() {
            return linux_feed::run();
        }
        if !std::env::args().any(|arg| arg == "--enable-actions") {
            eprintln!("--shared-shell requires --enable-actions: the Windows-style interface can send read receipts and other account changes.");
            std::process::exit(2);
        }
    }
    #[cfg(target_os = "linux")]
    if !demo::on() && !linux_shared_shell() {
        eprintln!("Linux currently supports offline demo mode only. Run: cargo run -p app --features demo -- --demo");
        std::process::exit(2);
    }
    let started = std::time::Instant::now();
    // One taqueria at a time: a second launch brings the running one back (from the tray too).
    // `--account` launches come from switching accounts, while the old process is still quitting.
    #[cfg(windows)]
    {
        let args: Vec<String> = std::env::args().collect();
        // Demo runs beside the live app, with separate settings.
        if !demo::on() && !net::tray::claim_single_instance(args.iter().any(|a| a == "--account"), args.iter().any(|a| a == "--background")) {
            return;
        }
    }
    gpui_kit::application().with_assets(Assets).run(move |cx: &mut App| {
        gpui_kit::init(cx);
        // A blinking caret in every text box, like Windows (530 ms phases).
        gpui_kit::base::Theme::global_mut(cx).cursor_blink = gpui_kit::base::input::CursorBlink::blinking(std::time::Duration::from_millis(530));
        ui::assets::register_fonts(cx);

        ui::theme::self_check();
        cx.set_global(ui::Appearance { pref: settings::theme_pref(), accent: settings::accent(), system_dark: net::accent::system_dark(), windows_accent: net::accent::windows_accent().unwrap_or(0x0095f6) });
        cx.set_global(cx.global::<ui::Appearance>().theme());
        watch_system(cx);
        #[cfg(feature = "demo")]
        let source: Arc<dyn crate::data::DataSource> = if demo::on() { Arc::new(demo::DemoSource) } else { Arc::new(start_live()) };
        #[cfg(not(feature = "demo"))]
        let source: Arc<dyn crate::data::DataSource> = Arc::new(start_live());
        cx.set_global(Users(Arc::new(source.users())));
        cx.set_global(crate::data::Overrides::default());
        cx.set_global(Data(source));
        images::init(cx);
        media::init(cx);
        classic::emoji_picker::init(cx);
        call::init(cx);
        presence::init(cx);
        budget::start(cx);
        // gpui-base read Windows "Animation effects" into App::reduce_motion during init.
        motion::set_reduced_motion(cx.reduce_motion());

        classic::bind_keys(cx);
        ink::bind_keys(cx);
        ui::ink::theme::set_windows_accent(cx.global::<ui::Appearance>().windows_accent);
        ui::ink::theme::set_spec(settings::ink_spec(), false);

        // Where you left it, if that spot is still on a connected screen; else centered.
        let centered = Bounds::centered(None, size(px(1280.), px(840.)), cx);
        let window_bounds = match settings::window_bounds() {
            Some(([x, y, w, h], max)) => {
                let b = Bounds::new(gpui_kit::point(px(x), px(y)), size(px(w), px(h)));
                // Enough of the title bar on some screen to grab it (a 1 px sliver doesn't count).
                let title = Bounds::new(b.origin, size(b.size.width, px(40.)));
                let visible = cx.displays().iter().any(|d| d.bounds().intersect(&title).size.width >= px(120.));
                match (visible, max) {
                    (true, true) => WindowBounds::Maximized(b),
                    (true, false) => WindowBounds::Windowed(b),
                    (false, _) => WindowBounds::Windowed(centered),
                }
            }
            None => WindowBounds::Windowed(centered),
        };
        let options = WindowOptions {
            window_bounds: Some(window_bounds),
            window_min_size: Some(size(px(960.), px(620.))),
            titlebar: Some(TitlebarOptions { title: Some(if cfg!(target_os = "linux") && demo::on() { "taqueria — offline demo" } else { net::APP_NAME }.into()), appears_transparent: cfg!(windows), traffic_light_position: None }),
            window_background: WindowBackgroundAppearance::Opaque,
            #[cfg(target_os = "linux")]
            app_id: Some("taqueria".into()),
            ..Default::default()
        };
        gpui_kit::open_window(options, cx, |window, cx| {
            // Zoom you left Lumen at (Ctrl + / Ctrl -).
            if let Some(z) = settings::zoom() {
                ui::zoom::set_zoom(z);
                window.set_rem_size(gpui_kit::px(16. * ui::zoom::zoom()));
            }
            let view = cx.new(|cx| Root::new(window, cx));
            // Closing hides Lumen to the tray (it keeps notifying); Quit from the tray menu exits.
            window.on_window_should_close(cx, |window, cx| {
                save_bounds(window);
                #[cfg(windows)]
                if settings::tray() {
                    // Hidden in the tray: posts / reels / notes go quiet (calls aren't media, they keep going).
                    media::pause(cx);
                    net::tray::hide_main_window();
                    return false;
                }
                #[cfg(target_os = "linux")]
                if linux_keep_in_tray(window, cx) { return false; }
                let _ = cx;
                true
            });
            // Cold-start metric: time from process start to the first frame being scheduled.
            window.on_next_frame(move |_, _| eprintln!("first frame after {:?}", started.elapsed()));
            view
        })
        .expect("failed to open window");
        cx.activate(true);
        #[cfg(all(target_os = "linux", feature = "linux-feed"))]
        if linux_shared_shell() && !demo::on() {
            net::taskbar::GAME_MODE.store(settings::game_mode(), std::sync::atomic::Ordering::Relaxed);
            linux_tray::start(cx);
        }
        #[cfg(windows)]
        {
            start_tray(cx);
            // Started with Windows: stay in the tray until opened.
            if std::env::args().any(|a| a == "--background") {
                cx.spawn(async move |cx| {
                    cx.background_executor().timer(std::time::Duration::from_millis(400)).await;
                    net::tray::hide_main_window();
                })
                .detach();
            }
        }
    });
}

//! Platform fallbacks for the offline Linux preview. No browser profile or network is opened.

#[cfg(not(feature = "linux-media"))]
fn unavailable<T>(feature: &str) -> Result<T, String> {
    Err(format!("{feature} is not available in the Linux preview"))
}

#[cfg(not(feature = "webkit-probe"))]
pub(crate) mod host {
    use crate::{Command, Event};
    use std::{
        path::PathBuf,
        sync::mpsc::{Receiver, Sender},
    };

    pub const BRIDGE_JS: &str = include_str!("bridge.js");

    pub fn run(
        _: PathBuf,
        rx: Receiver<Command>,
        ready: Sender<u32>,
        event: Box<dyn Fn(Event) + Send>,
    ) {
        let _ = ready.send(0);
        let message = "Instagram sign-in is not available in the Linux preview";
        event(Event::Failed(message.into()));
        for cmd in rx {
            match cmd {
                Command::Request { reply, .. } => {
                    let _ = reply.send(Err(message.into()));
                }
                Command::Shutdown => break,
                _ => {}
            }
        }
    }

    pub fn wake(_: u32) {}

    #[test]
    fn rejects_live_requests_without_opening_a_profile() {
        use std::{path::PathBuf, sync::mpsc, time::Duration};

        let (tx, events) = mpsc::channel();
        let net = crate::Net::start(PathBuf::new(), move |event| {
            let _ = tx.send(event);
        });
        let timeout = Duration::from_secs(2);
        assert!(matches!(
            events.recv_timeout(timeout),
            Ok(crate::Event::Failed(_))
        ));
        assert!(matches!(
            net.api_get("/robots.txt").recv_timeout(timeout),
            Ok(Err(_))
        ));
        net.shutdown();
    }
}

#[cfg(feature = "linux-media")]
#[path = "linux_accent.rs"]
pub mod accent;

#[cfg(not(feature = "linux-media"))]
pub mod accent {
    pub fn reduced_motion() -> bool {
        false
    }
    pub fn windows_accent() -> Option<u32> {
        None
    }
    pub fn system_dark() -> bool {
        true
    }
    pub fn watch(_: impl Fn() + Send + 'static) {}
}

#[cfg(feature = "linux-media")]
#[path = "linux_capture.rs"]
pub mod capture;

#[cfg(not(feature = "linux-media"))]
pub mod capture {
    use super::{media::Frame, unavailable};

    pub struct Recorder {
        _private: (),
    }
    pub struct VoiceClip {
        pub m4a: Vec<u8>,
        pub amplitudes: Vec<f32>,
        pub duration_ms: u64,
    }
    pub const WAVE_RATE: f32 = 10.0;

    pub fn thumbnail(_: &str, _: u32) -> Result<Frame, String> {
        unavailable("Video thumbnails")
    }

    impl Recorder {
        pub fn start() -> Result<Self, String> {
            unavailable("Recording")
        }
        pub fn elapsed_ms(&self) -> u64 {
            0
        }
        pub fn finish(self) -> Result<VoiceClip, String> {
            unavailable("Recording")
        }
    }
}

pub mod cdn {
    #[cfg(not(feature = "webkit-probe"))]
    use super::unavailable;

    #[cfg(not(feature = "webkit-probe"))]
    pub fn get(_: &str) -> Result<Vec<u8>, String> {
        unavailable("CDN access")
    }

    #[cfg(feature = "webkit-probe")]
    pub fn get(raw: &str) -> Result<Vec<u8>, String> {
        get_small(raw, "Accept: image/jpeg,image/webp;q=0.9,*/*;q=0.5")
    }

    #[cfg(feature = "webkit-probe")]
    fn cdn_url(raw: &str) -> Result<url::Url, String> {
        let url = url::Url::parse(raw).map_err(|_| "Invalid CDN URL")?;
        let allowed = url.domain().is_some_and(|host| {
            host.ends_with(".cdninstagram.com")
                || host.ends_with(".fbcdn.net")
                || host == "cdn.fbsbx.com"
        });
        if url.scheme() != "https"
            || !allowed
            || !url.username().is_empty()
            || url.password().is_some()
            || url.port().is_some()
        {
            return Err("Not an HTTPS Instagram CDN URL".into());
        }
        Ok(url)
    }

    #[cfg(feature = "linux-media")]
    pub(super) fn validate(raw: &str) -> Result<(), String> {
        cdn_url(raw).map(|_| ())
    }

    /// Photos use signed public URLs. Never send Instagram cookies or follow redirects.
    #[cfg(feature = "webkit-probe")]
    pub fn get_image(raw: &str) -> Result<Vec<u8>, String> {
        get_small(raw, "Accept: image/jpeg,image/webp,image/png")
    }

    #[cfg(feature = "webkit-probe")]
    fn get_small(raw: &str, accept: &str) -> Result<Vec<u8>, String> {
        let mut bytes = Vec::new();
        fetch_into(raw, accept, 16 * 1024 * 1024, "15", &mut bytes)?;
        Ok(bytes)
    }

    /// Download an MP4 into a new, private staging file owned by the caller.
    /// Signed URLs need no cookies. Do not follow redirects or accept partial responses.
    #[cfg(feature = "webkit-probe")]
    pub fn stage_video(raw: &str, file: &mut std::fs::File) -> Result<(), String> {
        use std::io::{Read, Seek, SeekFrom};
        fetch_into(raw, "Accept: video/mp4,*/*;q=0.5", MEDIA_MAX, "120", file)?;
        let mut header = [0; 8];
        if file.seek(SeekFrom::Start(0)).is_err()
            || file.read_exact(&mut header).is_err()
            || &header[4..] != b"ftyp"
        {
            return Err("The CDN didn’t return a supported MP4".into());
        }
        Ok(())
    }

    #[cfg(feature = "webkit-probe")]
    const MEDIA_MAX: u64 = 256 * 1024 * 1024;

    #[cfg(feature = "webkit-probe")]
    fn fetch_into(
        raw: &str,
        accept: &str,
        max: u64,
        timeout: &str,
        output: &mut impl std::io::Write,
    ) -> Result<(), String> {
        use std::{
            io::Read,
            process::{Command, Stdio},
        };
        let url = cdn_url(raw)?;
        let mut curl = Command::new("curl")
            .args([
                "--disable",
                "--silent",
                "--fail",
                "--globoff",
                "--proto",
                "=https",
                "--connect-timeout",
                "5",
                "--max-time",
                timeout,
                "--max-filesize",
                &max.to_string(),
                "--header",
                accept,
                "--write-out",
                "%{stderr}%{http_code}",
                "--url",
                url.as_str(),
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|_| "Couldn’t start curl")?;
        let copied = std::io::copy(&mut curl.stdout.take().unwrap().take(max + 1), output);
        // Also enforce the limit on curl versions that can't cap chunked responses.
        if !copied.is_ok_and(|size| size > 0 && size <= max) {
            let _ = curl.kill();
            let _ = curl.wait();
            return Err(
                "CDN transfer failed, returned no bytes, or exceeded its size limit".into(),
            );
        }
        let response = curl.wait_with_output().map_err(|_| "CDN transfer failed")?;
        if !response.status.success() || response.stderr != b"200" {
            return Err("CDN download failed or expired".into());
        }
        Ok(())
    }

    #[cfg(all(test, feature = "webkit-probe"))]
    #[test]
    fn only_https_instagram_cdn_hosts_pass() {
        assert!(cdn_url("https://scontent.cdninstagram.com/img.jpg?token=example").is_ok());
        for raw in [
            "http://a.fbcdn.net/a",
            "https://a.fbcdn.net.evil.test/a",
            "https://a.fbcdn.net@evil.test/a",
            "https://user@a.fbcdn.net/a",
            "https://a.fbcdn.net:8443/a",
        ] {
            assert!(cdn_url(raw).is_err(), "{raw}");
        }
    }
    #[cfg(feature = "webkit-probe")]
    pub fn download(
        raw: &str,
        to: &mut impl std::io::Write,
        mut progress: impl FnMut(u32),
    ) -> Result<(), String> {
        fetch_into(raw, "Accept: */*", MEDIA_MAX, "120", to)?;
        progress(100);
        Ok(())
    }

    #[cfg(not(feature = "webkit-probe"))]
    pub fn download(
        _: &str,
        _: &mut impl std::io::Write,
        _: impl FnMut(u32),
    ) -> Result<(), String> {
        unavailable("Downloads")
    }
}

pub mod emoji {
    pub struct Renderer;
    impl Renderer {
        pub fn new() -> Option<Self> {
            None
        }
        pub fn render(&self, _: &str, _: u32) -> Option<Vec<u8>> {
            None
        }
    }
}

#[cfg(feature = "linux-media")]
#[path = "linux_hotkey.rs"]
pub mod hotkey;

#[cfg(not(feature = "linux-media"))]
pub mod hotkey {
    use std::sync::atomic::AtomicU32;

    pub enum Hotkey {
        Mute,
        Talk(bool),
    }
    pub static PTT_KEY: AtomicU32 = AtomicU32::new(0);
    pub fn start(_: impl Fn(Hotkey) + Send + Sync + 'static) {}
    pub fn set_active(_: bool) {}
    pub fn capture() -> Option<u32> {
        None
    }
    pub fn key_name(_: u32) -> String {
        "Unavailable".into()
    }
}

#[cfg(feature = "linux-media")]
#[path = "linux_media.rs"]
pub mod media;

#[cfg(not(feature = "linux-media"))]
pub mod media {
    use super::unavailable;

    pub struct Frame {
        pub width: u32,
        pub height: u32,
        pub bgra: Vec<u8>,
        pub seq: u64,
    }
    pub struct Player {
        _private: (),
    }
    impl Player {
        pub fn audio(_: &str, _: bool) -> Result<Self, String> {
            unavailable("Audio playback")
        }
        pub fn video(
            _: &str,
            _: u32,
            _: u32,
            _: bool,
            _: impl Fn() + Send + Sync + 'static,
        ) -> Result<Self, String> {
            unavailable("Video playback")
        }
        pub fn bundled(_: &str, _: &[u8], _: bool) -> Result<Self, String> {
            unavailable("Audio playback")
        }
        pub fn take_frame(&self) -> Option<Frame> {
            None
        }
        pub fn frame_seq(&self) -> u64 {
            0
        }
        pub fn play(&self) {}
        pub fn pause(&self) {}
        pub fn is_playing(&self) -> bool {
            false
        }
        pub fn set_muted(&self, _: bool) {}
        pub fn set_volume(&self, _: f32) {}
        pub fn is_muted(&self) -> bool {
            true
        }
        pub fn seek(&self, _: u64) {}
        pub fn progress(&self) -> (u64, u64) {
            (0, 0)
        }
        pub fn ended(&self) -> bool {
            true
        }
    }
}

pub mod memory {
    pub fn total() -> u64 {
        std::fs::read_to_string("/proc/self/status")
            .ok()
            .and_then(|status| {
                status.lines().find_map(|line| {
                    line.strip_prefix("VmRSS:")?
                        .split_whitespace()
                        .next()?
                        .parse::<u64>()
                        .ok()
                })
            })
            .unwrap_or(0)
            .saturating_mul(1024)
    }
    pub fn trim_all() {}
}

pub mod taskbar {
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
    static UNREAD: AtomicU32 = AtomicU32::new(0);

    pub static GAME_MODE: AtomicBool = AtomicBool::new(false);
    pub const JUMPS: [(&str, &str); 4] = [
        ("home", "Home"),
        ("messages", "Messages"),
        ("notifications", "Notifications"),
        ("new-message", "New message"),
    ];
    pub fn game_running() -> bool {
        GAME_MODE.load(Relaxed)
    }
    pub fn flash() {}
    pub fn set_badge(count: u32) {
        UNREAD.store(count, Relaxed);
    }
    pub fn unread() -> u32 {
        UNREAD.load(Relaxed)
    }
    pub fn go_arg() -> usize {
        0
    }
}

pub mod toast {
    use std::{
        path::Path,
        sync::{
            Arc,
            atomic::{AtomicUsize, Ordering::Relaxed},
        },
        time::Duration,
    };

    static ACTIVE: AtomicUsize = AtomicUsize::new(0);

    struct Slot;
    impl Drop for Slot {
        fn drop(&mut self) {
            ACTIVE.fetch_sub(1, Relaxed);
        }
    }

    fn body_text(value: &str) -> String {
        let mut body = String::new();
        for c in value
            .chars()
            .filter(|c| !c.is_control() || *c == '\n')
            .take(1024)
        {
            match c {
                '<' => body.push_str("&lt;"),
                '>' => body.push_str("&gt;"),
                '&' => body.push_str("&amp;"),
                _ => body.push(c),
            }
        }
        body
    }

    pub enum Action {
        Open { tag: String },
        Reply { tag: String, text: String },
        Call { join: bool },
        CallIgnore,
    }
    #[derive(Clone)]
    pub struct Toasts(Arc<dyn Fn(Action) + Send + Sync>, Arc<AtomicUsize>);
    impl Toasts {
        pub fn start(action: impl Fn(Action) + Send + Sync + 'static) -> Self {
            Self(Arc::new(action), Arc::default())
        }
        pub fn show(&self, tag: &str, title: &str, text: &str, avatar: Option<&Path>) {
            self.show_plain(tag, title, text, avatar);
        }
        pub fn show_plain(&self, tag: &str, title: &str, text: &str, avatar: Option<&Path>) {
            if ACTIVE
                .try_update(Relaxed, Relaxed, |n| (n < 8).then_some(n + 1))
                .is_err()
            {
                return;
            }
            let slot = Slot;
            let tag = tag.to_owned();
            let title: String = title
                .chars()
                .filter(|c| !c.is_control())
                .take(180)
                .collect();
            let body = body_text(text);
            let avatar = avatar.map(Path::to_owned);
            let action = self.0.clone();
            let _ = std::thread::Builder::new()
                .name("taqueria-notification".into())
                .spawn(move || {
                    let _slot = slot;
                    smol::block_on(async {
                        let mut notification = notify_rust::Notification::new();
                        notification
                            .appname("Taqueria")
                            .summary(&title)
                            .body(&body)
                            .timeout(12_000)
                            .action("default", "Open Taqueria");
                        if let Some(icon) = avatar
                            .as_ref()
                            .filter(|path| path.is_absolute())
                            .and_then(|p| p.to_str())
                        {
                            notification.icon(icon);
                        }
                        let Some(handle) = smol::future::race(
                            async { notification.show_async().await.ok() },
                            async {
                                smol::Timer::after(Duration::from_secs(5)).await;
                                None
                            },
                        )
                        .await
                        else {
                            return;
                        };
                        smol::future::race(
                            handle.wait_for_action_async(|value| {
                                if value.is_default_action() {
                                    action(Action::Open { tag });
                                }
                            }),
                            async {
                                smol::Timer::after(Duration::from_secs(30)).await;
                            },
                        )
                        .await;
                    });
                });
        }
        pub fn show_call(&self, caller: &str, video: bool) {
            let generation = self.1.fetch_add(1, Relaxed).wrapping_add(1);
            if ACTIVE
                .try_update(Relaxed, Relaxed, |n| (n < 9).then_some(n + 1))
                .is_err()
            {
                return;
            }
            let slot = Slot;
            let current = self.1.clone();
            let caller = body_text(caller);
            let action = self.0.clone();
            let _ = std::thread::Builder::new()
                .name("taqueria-call-notification".into())
                .spawn(move || {
                    let _slot = slot;
                    smol::block_on(async {
                        let mut note = notify_rust::Notification::new();
                        note.appname("Taqueria")
                            .summary(if video {
                                "Incoming Instagram video call"
                            } else {
                                "Incoming Instagram call"
                            })
                            .body(&caller)
                            .timeout(30_000)
                            .action("join", "Join")
                            .action("decline", "Decline")
                            .action("ignore", "Ignore");
                        let Some(handle) =
                            smol::future::race(async { note.show_async().await.ok() }, async {
                                smol::Timer::after(Duration::from_secs(5)).await;
                                None
                            })
                            .await
                        else {
                            return;
                        };
                        smol::future::race(
                            handle.wait_for_action_async(|value| {
                                if current.load(Relaxed) != generation {
                                    return;
                                }
                                if let notify_rust::NotificationResponse::Action(id) = value {
                                    match id.as_str() {
                                        "join" => action(Action::Call { join: true }),
                                        "decline" => action(Action::Call { join: false }),
                                        "ignore" => action(Action::CallIgnore),
                                        _ => {}
                                    }
                                }
                            }),
                            async {
                                let deadline = std::time::Instant::now() + Duration::from_secs(30);
                                while current.load(Relaxed) == generation
                                    && std::time::Instant::now() < deadline
                                {
                                    smol::Timer::after(Duration::from_millis(200)).await;
                                }
                            },
                        )
                        .await;
                        smol::future::race(handle.close_async(), async {
                            smol::Timer::after(Duration::from_secs(2)).await;
                        })
                        .await;
                    });
                });
        }
        pub fn hide_call(&self) {
            self.1.fetch_add(1, Relaxed);
        }
    }

    #[test]
    fn notification_body_is_plain_text() {
        assert_eq!(
            body_text("<b>hey</b> &\0 ok\n"),
            "&lt;b&gt;hey&lt;/b&gt; &amp; ok\n"
        );
    }
}

pub mod tray {
    use std::path::PathBuf;
    pub enum Material {
        None,
        Mica,
        MicaAlt,
        Acrylic,
    }
    pub fn downloads_dir() -> Option<PathBuf> {
        let output = std::process::Command::new("xdg-user-dir")
            .arg("DOWNLOAD")
            .output()
            .ok()?;
        let path = PathBuf::from(
            std::str::from_utf8(&output.stdout)
                .ok()?
                .trim_end_matches('\n'),
        );
        (output.status.success() && path.is_absolute()).then_some(path)
    }
    pub fn show_main_window() {}
    pub fn set_dark_frame(_: bool) {}
    pub fn has_materials() -> bool {
        false
    }
    pub fn set_material(_: Material) -> bool {
        false
    }
    #[cfg(feature = "linux-media")]
    pub fn set_start_with_windows(on: bool) -> Result<(), String> {
        let config = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
            .ok_or("No desktop configuration directory")?;
        let path = config.join("autostart/taqueria-shared-shell.desktop");
        let exe = std::env::current_exe().map_err(|err| err.to_string())?;
        set_autostart(&path, &exe, on).map_err(|err| err.to_string())
    }

    #[cfg(feature = "linux-media")]
    fn set_autostart(
        path: &std::path::Path,
        exe: &std::path::Path,
        on: bool,
    ) -> std::io::Result<()> {
        use std::io::{self, Write};
        const MARKER: &str = "# Managed by Taqueria\n";
        match std::fs::symlink_metadata(path) {
            Ok(meta)
                if meta.is_file()
                    && meta.len() <= 8192
                    && std::fs::read_to_string(path)?.starts_with(MARKER) =>
            {
                if !on {
                    return std::fs::remove_file(path);
                }
            }
            Ok(_) => {
                return Err(io::Error::other(
                    "Unrecognized desktop entry; leaving it unchanged",
                ));
            }
            Err(err) if err.kind() == io::ErrorKind::NotFound => {
                if !on {
                    return Ok(());
                }
            }
            Err(err) => return Err(err),
        }
        let exe = exe
            .to_str()
            .filter(|name| !name.contains(['\\', '"', '$', '`', '%', '\n', '\r', '\t']))
            .ok_or_else(|| {
                io::Error::other("Executable path cannot be used in an autostart entry")
            })?;
        let dir = path
            .parent()
            .ok_or_else(|| io::Error::other("Invalid autostart path"))?;
        std::fs::create_dir_all(dir)?;
        let mut file = tempfile::NamedTempFile::new_in(dir)?;
        write!(
            file,
            "{MARKER}[Desktop Entry]\nType=Application\nName=Taqueria\nExec=\"{exe}\" --shared-shell --enable-actions\nIcon=taqueria\nTerminal=false\n"
        )?;
        file.persist(path).map_err(|err| err.error)?;
        Ok(())
    }

    #[cfg(not(feature = "linux-media"))]
    pub fn set_start_with_windows(_: bool) -> Result<(), String> {
        super::unavailable("Autostart")
    }

    #[cfg(all(test, feature = "linux-media"))]
    #[test]
    fn autostart_only_manages_its_own_entry() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("autostart/taqueria-shared-shell.desktop");
        let exe = std::path::Path::new("/tmp/Taqueria Demo/taqueria");
        set_autostart(&path, exe, true).unwrap();
        assert!(
            std::fs::read_to_string(&path)
                .unwrap()
                .contains("\"/tmp/Taqueria Demo/taqueria\" --shared-shell --enable-actions")
        );
        set_autostart(&path, exe, false).unwrap();
        assert!(!path.exists());
        std::fs::write(&path, "unrecognized").unwrap();
        assert!(set_autostart(&path, exe, true).is_err());
        assert!(set_autostart(&path, exe, false).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "unrecognized");
    }
    pub fn hide_share_bar() -> bool {
        false
    }
}

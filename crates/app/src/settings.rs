//! Lumen's own small settings (zoom, theme, sound...), in `%LOCALAPPDATA%\Lumen\settings.json`.

use std::path::PathBuf;

fn path() -> PathBuf {
    #[cfg(windows)]
    let dir = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join("Lumen");
    #[cfg(target_os = "linux")]
    let dir = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
        .expect("set XDG_CONFIG_HOME or HOME to store taqueria settings")
        .join("taqueria");
    dir.join(if crate::demo::on() { "settings-demo.json" } else { "settings.json" })
}

/// Parsed once, then served from memory (render paths read these); every write refreshes it.
static CACHE: std::sync::Mutex<Option<serde_json::Value>> = std::sync::Mutex::new(None);

fn read() -> serde_json::Value {
    CACHE.lock().unwrap().get_or_insert_with(|| std::fs::read_to_string(path()).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_else(|| serde_json::json!({}))).clone()
}

/// Every setting saves through here, so the folder always exists first (a fresh install's first
/// save used to vanish when it wasn't one of the savers that made the folder).
fn write(v: &serde_json::Value) {
    *CACHE.lock().unwrap() = Some(v.clone());
    let p = path();
    let saved = p.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|_| std::fs::write(&p, v.to_string()));
    if let Err(e) = saved {
        eprintln!("[settings] couldn't save {}: {e}", p.display());
    }
}

fn decode_emoji_char(v: &serde_json::Value) -> Option<char> {
    v.as_str().and_then(|s| {
        let mut chars = s.chars();
        let c = chars.next()?;
        (chars.next().is_none() && !c.is_ascii() && !c.is_control()).then_some(c)
    })
}

/// Local presets for the six reaction buttons. These don't change Instagram's settings.
fn decode_quick_reactions(v: &serde_json::Value) -> [char; 6] {
    let mut reactions = mock::REACTIONS;
    if let Some(saved) = v.as_array() {
        for (slot, value) in reactions.iter_mut().zip(saved) {
            if let Some(c) = decode_emoji_char(value) {
                *slot = c;
            }
        }
    }
    reactions
}

fn decode_double_click_reaction(v: &serde_json::Value) -> char {
    decode_emoji_char(&v["double_click_reaction"]).unwrap_or_else(|| decode_quick_reactions(&v["quick_reactions"])[0])
}

/// Custom emoji override for double-clicking a message (`None` = follows `quick_reactions()[0]`).
pub fn custom_double_click_reaction() -> Option<char> {
    decode_emoji_char(&read()["double_click_reaction"])
}

/// Emoji applied when double-clicking a message bubble.
pub fn double_click_reaction() -> char {
    decode_double_click_reaction(&read())
}

pub fn set_double_click_reaction(emoji: Option<char>) {
    let mut settings = read();
    match emoji {
        Some(c) => settings["double_click_reaction"] = c.to_string().into(),
        None => {
            if let Some(obj) = settings.as_object_mut() {
                obj.remove("double_click_reaction");
            }
        }
    }
    write(&settings);
}

pub fn quick_reactions() -> [char; 6] {
    decode_quick_reactions(&read()["quick_reactions"])
}

pub fn set_quick_reaction(slot: usize, emoji: char) {
    let mut settings = read();
    let mut reactions = decode_quick_reactions(&settings["quick_reactions"]);
    let Some(current) = reactions.get_mut(slot) else { return };
    *current = emoji;
    settings["quick_reactions"] = serde_json::json!(reactions.map(|c| c.to_string()));
    write(&settings);
}

#[test]
fn reaction_slots_preserve_defaults_for_missing_or_invalid_values() {
    let row = decode_quick_reactions(&serde_json::json!(["🔥", "a", "😀😀", null]));
    assert_eq!(row[0], '🔥');
    assert_eq!(row[1..], mock::REACTIONS[1..]);
}

pub const MESSAGE_PIN_LIMIT: usize = 3;

fn decode_message_pins(value: &serde_json::Value) -> Vec<u64> {
    value.as_array().into_iter().flatten().filter_map(|id| id.as_u64()).take(MESSAGE_PIN_LIMIT).collect()
}

pub fn message_pins(thread: u64) -> Vec<u64> {
    decode_message_pins(&read()["message_pins"][thread.to_string()])
}

/// Set a local pin. Returns false when the per-chat limit would be exceeded.
pub fn set_message_pin(thread: u64, message: u64, pin: bool) -> bool {
    let mut settings = read();
    let key = thread.to_string();
    let mut ids = decode_message_pins(&settings["message_pins"][&key]);
    let present = ids.contains(&message);
    if present == pin { return true; }
    if pin && ids.len() >= MESSAGE_PIN_LIMIT { return false; }
    if pin { ids.insert(0, message); } else { ids.retain(|id| *id != message); }
    if !settings["message_pins"].is_object() {
        settings["message_pins"] = serde_json::json!({});
    }
    if let Some(pins) = settings["message_pins"].as_object_mut() {
        if ids.is_empty() { pins.remove(&key); } else { pins.insert(key, serde_json::json!(ids)); }
    }
    write(&settings);
    true
}

/// The zoom you left Lumen at.
pub fn zoom() -> Option<f32> {
    read()["zoom"].as_f64().map(|z| z as f32)
}

/// Where the window was last: (x, y, width, height) in logical px, and whether it was maximized.
pub fn window_bounds() -> Option<([f32; 4], bool)> {
    let w = &read()["window"];
    let b: Vec<f32> = w["bounds"].as_array()?.iter().filter_map(|v| v.as_f64().map(|v| v as f32)).collect();
    (b.len() == 4 && b[2] >= 400. && b[3] >= 300.).then(|| ([b[0], b[1], b[2], b[3]], w["maximized"].as_bool().unwrap_or(false)))
}

pub fn save_window_bounds(b: [f32; 4], maximized: bool) {
    let mut v = read();
    v["window"] = serde_json::json!({ "bounds": b, "maximized": maximized });
    write(&v);
}

pub fn save_zoom(z: f32) {
    let mut v = read();
    v["zoom"] = (z as f64).into();
    write(&v);
}

/// The DM list width you dragged it to.
/// The emoji picker's skin tone: 0 default yellow, 1 light … 5 dark.
pub fn emoji_tone() -> usize {
    read()["emoji_tone"].as_u64().map_or(0, |t| (t as usize).min(5))
}

pub fn save_emoji_tone(t: usize) {
    let mut v = read();
    v["emoji_tone"] = (t as u64).into();
    write(&v);
}

pub fn inbox_w() -> Option<f32> {
    read()["inbox_w"].as_f64().map(|w| w as f32)
}

pub fn save_inbox_w(w: f32) {
    let mut v = read();
    v["inbox_w"] = (w as f64).into();
    write(&v);
}

fn decode_sound(v: &serde_json::Value, vol_key: &str, mute_key: &str) -> (f32, bool) {
    let volume = v[vol_key].as_f64().filter(|x| x.is_finite()).map_or(1.0, |x| (x as f32).clamp(0., 1.));
    (volume, v[mute_key].as_bool().unwrap_or(false))
}

/// Video volume and mute you left on, shared by the feed, reels and chats.
pub fn sound() -> (f32, bool) {
    decode_sound(&read(), "volume", "muted")
}

pub fn save_sound(volume: f32, muted: bool) {
    let mut v = read();
    v["volume"] = (volume.clamp(0., 1.) as f64).into();
    v["muted"] = muted.into();
    write(&v);
}

/// Story video volume and mute you left on, kept separate from the feed, reels and chats.
pub fn story_sound() -> (f32, bool) {
    decode_sound(&read(), "story_volume", "story_muted")
}

pub fn save_story_sound(volume: f32, muted: bool) {
    let mut v = read();
    v["story_volume"] = (volume.clamp(0., 1.) as f64).into();
    v["story_muted"] = muted.into();
    write(&v);
}

#[test]
fn sound_settings_keep_stories_separate_from_other_videos() {
    let saved = serde_json::json!({ "volume": 0.25, "muted": true });
    assert_eq!(decode_sound(&saved, "volume", "muted"), (0.25, true));
    assert_eq!(decode_sound(&saved, "story_volume", "story_muted"), (1.0, false));

    let both = serde_json::json!({
        "volume": -0.5,
        "muted": true,
        "story_volume": 0.6,
        "story_muted": false
    });
    assert_eq!(decode_sound(&both, "volume", "muted"), (0.0, true));
    assert_eq!(decode_sound(&both, "story_volume", "story_muted"), (0.6, false));
}

/// Which interface draws taqueria. Switchable any time; survives updates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Interface {
    New,
    Classic,
}

/// `None`: never chosen. Someone updating from before the redesign gets asked once.
pub fn interface() -> Option<Interface> {
    match read()["interface"].as_str() {
        Some("new") => Some(Interface::New),
        Some("classic") => Some(Interface::Classic),
        _ => None,
    }
}

pub fn set_interface(i: Interface) {
    set_str("interface", if i == Interface::New { "new" } else { "classic" });
}

/// Settings were saved before (by any version): this isn't a fresh install.
pub fn existing_user() -> bool {
    read().as_object().is_some_and(|o| !o.is_empty())
}

/// Light / dark / follow Windows (default).
pub fn theme_pref() -> ui::Pref {
    ui::Pref::from_key(read()["theme"].as_str().unwrap_or(""))
}

pub fn accent() -> ui::Accent {
    ui::Accent::from_key(read()["accent"].as_str().unwrap_or(""))
}

pub fn set_str(key: &str, val: &str) {
    let mut v = read();
    v[key] = val.into();
    write(&v);
}

/// Closing the window keeps Lumen running in the tray (default on).
pub fn tray() -> bool {
    read()["tray"].as_bool().unwrap_or(true)
}

/// Calm feed: no reels or videos, no suggested posts or people (default off).
pub fn calm_feed() -> bool {
    read()["calm_feed"].as_bool().unwrap_or(false)
}

fn decode_bool(v: &serde_json::Value, key: &str, default: bool) -> bool {
    v[key].as_bool().unwrap_or(default)
}

/// Double-clicking a message bubble likes it with ❤ (default on).
pub fn double_click_like() -> bool {
    decode_bool(&read(), "double_click_like", true)
}

/// Double-clicking a message you already reacted to removes your reaction (default on).
pub fn double_click_unlike() -> bool {
    decode_bool(&read(), "double_click_unlike", true)
}

/// Middle-clicking a message bubble enters reply mode (default on).
pub fn middle_click_reply() -> bool {
    decode_bool(&read(), "middle_click_reply", true)
}

/// Middle-click autoscroll anywhere in the app (default on).
pub fn middle_click_autoscroll() -> bool {
    decode_bool(&read(), "middle_click_autoscroll", true)
}

/// Round the outer left corners of the photo/reel in the post view dialog (default on).
pub fn rounded_post_media() -> bool {
    decode_bool(&read(), "rounded_post_media", true)
}

#[test]
fn double_click_reaction_falls_back_to_first_toolbar_emoji() {
    let default = serde_json::json!({});
    assert_eq!(decode_double_click_reaction(&default), mock::REACTIONS[0]);

    let toolbar = serde_json::json!({ "quick_reactions": ["🔥", "😂"] });
    assert_eq!(decode_double_click_reaction(&toolbar), '🔥');

    let custom = serde_json::json!({ "quick_reactions": ["🔥", "😂"], "double_click_reaction": "👍" });
    assert_eq!(decode_double_click_reaction(&custom), '👍');

    let invalid = serde_json::json!({ "quick_reactions": ["🔥", "😂"], "double_click_reaction": "abc" });
    assert_eq!(decode_double_click_reaction(&invalid), '🔥');
}

#[test]
fn message_gesture_settings_default_to_on() {
    let empty = serde_json::json!({});
    assert!(decode_bool(&empty, "double_click_like", true));
    assert!(decode_bool(&empty, "double_click_unlike", true));
    assert!(decode_bool(&empty, "middle_click_reply", true));
    assert!(decode_bool(&empty, "middle_click_autoscroll", true));
    assert!(decode_bool(&empty, "rounded_post_media", true));

    let saved = serde_json::json!({
        "double_click_like": false,
        "double_click_unlike": false,
        "middle_click_reply": false,
        "middle_click_autoscroll": false,
        "rounded_post_media": false
    });
    assert!(!decode_bool(&saved, "double_click_like", true));
    assert!(!decode_bool(&saved, "double_click_unlike", true));
    assert!(!decode_bool(&saved, "middle_click_reply", true));
    assert!(!decode_bool(&saved, "middle_click_autoscroll", true));
    assert!(!decode_bool(&saved, "rounded_post_media", true));
}

/// Your call devices: browser device ids for "mic", "cam", "speaker" (missing: Windows' default).
pub fn call_devices() -> serde_json::Value {
    let d = read()["call_devices"].clone();
    if d.is_object() { d } else { serde_json::json!({}) }
}

pub fn set_call_device(which: &str, id: &str) {
    let mut v = read();
    let mut d = call_devices();
    d[which] = id.into();
    *net::CALL_DEVICES.lock().unwrap() = d.to_string();
    v["call_devices"] = d;
    write(&v);
}

/// Push-to-talk key (Windows virtual-key code); 0 is off.
pub fn ptt_key() -> u32 {
    read()["ptt_key"].as_u64().unwrap_or(0) as u32
}

pub fn set_ptt_key(vk: u32) {
    let mut v = read();
    v["ptt_key"] = vk.into();
    write(&v);
    net::hotkey::PTT_KEY.store(vk, std::sync::atomic::Ordering::Relaxed);
}

/// Quiet while a fullscreen game runs (default on).
pub fn game_mode() -> bool {
    read()["game_mode"].as_bool().unwrap_or(cfg!(windows))
}

/// Lumen starts (hidden in the tray) when you sign in to Windows.
pub fn start_with_windows() -> bool {
    read()["start_with_windows"].as_bool().unwrap_or(false)
}

pub fn set(key: &str, on: bool) {
    let mut v = read();
    v[key] = on.into();
    write(&v);
}

/// The account this Lumen runs as (`--account <id>`; else your default account).
pub fn account() -> String {
    static ID: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    ID.get_or_init(|| {
        let args: Vec<String> = std::env::args().collect();
        args.iter().position(|a| a == "--account").and_then(|i| args.get(i + 1)).filter(|id| id.bytes().all(|b| b.is_ascii_alphanumeric())).cloned().unwrap_or_else(default_account)
    })
    .clone()
}

/// The account a plain launch (Start menu, starting with Windows) opens.
pub fn default_account() -> String {
    read()["default_account"].as_str().filter(|id| !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric())).unwrap_or("main").to_owned()
}

/// Onboarding step to show: `Some(0)` on first run, `None` once finished.
pub fn onboard_step() -> Option<u8> {
    if crate::demo::on() {
        return None;
    }
    match read()["onboard"].as_u64() {
        None => Some(0),
        // 4 (an older "finished") and 100 both mean done.
        Some(s) => (s < 4).then_some(s as u8),
    }
}

/// `None` marks onboarding finished. Stored steps stop at 3, since 4 meant "finished" before the
/// cache step was added; quitting on the last step resumes one step early.
pub fn set_onboard_step(step: Option<u8>) {
    let mut v = read();
    v["onboard"] = step.map_or(100, |s| u64::from(s.min(3))).into();
    write(&v);
}

/// Where the disk cache (images, last inbox) lives: `%LOCALAPPDATA%\Lumen\cache` unless moved.
pub fn cache_dir() -> PathBuf {
    read()["cache_dir"].as_str().filter(|s| !s.is_empty()).map(PathBuf::from).unwrap_or_else(default_cache_dir)
}

pub fn default_cache_dir() -> PathBuf {
    path().with_file_name("cache")
}

/// Where saved photos and videos go: Windows' Downloads folder unless you picked another.
pub fn download_dir() -> PathBuf {
    custom_download_dir().unwrap_or_else(|| {
        let home = || std::env::var_os("USERPROFILE").map(|h| PathBuf::from(h).join("Downloads"));
        net::tray::downloads_dir().or_else(home).unwrap_or_else(std::env::temp_dir)
    })
}

pub fn custom_download_dir() -> Option<PathBuf> {
    read()["download_dir"].as_str().filter(|s| !s.is_empty()).map(PathBuf::from)
}

/// `None`: back to Downloads.
pub fn set_download_dir(dir: Option<PathBuf>) {
    set_str("download_dir", &dir.map(|d| d.to_string_lossy().into_owned()).unwrap_or_default());
}

/// Move the cache into `<picked>\taqueria-cache` (or back to the default with `None`). Blocking:
/// files move by rename on the same drive, else copy then delete. Returns the new folder.
pub fn move_cache(picked: Option<PathBuf>) -> Result<PathBuf, String> {
    let old = cache_dir();
    let new = picked.map_or_else(default_cache_dir, |p| p.join("taqueria-cache"));
    if new == old {
        return Ok(new);
    }
    if new.starts_with(&old) {
        return Err("That folder is inside the current cache".into());
    }
    std::fs::create_dir_all(&new).map_err(|e| format!("Can't use that folder: {e}"))?;
    move_tree(&old, &new).map_err(|e| format!("Moving the cache failed: {e}"))?;
    let mut v = read();
    v["cache_dir"] = if new == default_cache_dir() { serde_json::Value::Null } else { new.to_string_lossy().into_owned().into() };
    write(&v);
    crate::images::reset_disk_dir();
    // Only ever our own folder: the default one or a `taqueria-cache` we made.
    if old == default_cache_dir() || old.file_name().is_some_and(|n| n == "taqueria-cache") {
        let _ = std::fs::remove_dir_all(&old);
    }
    Ok(new)
}

fn move_tree(from: &std::path::Path, to: &std::path::Path) -> std::io::Result<()> {
    let Ok(rd) = std::fs::read_dir(from) else { return Ok(()) };
    for e in rd.flatten() {
        let (src, dst) = (e.path(), to.join(e.file_name()));
        if e.file_type()?.is_dir() {
            std::fs::create_dir_all(&dst)?;
            move_tree(&src, &dst)?;
        } else if std::fs::rename(&src, &dst).is_err() {
            std::fs::copy(&src, &dst)?;
            let _ = std::fs::remove_file(&src);
        }
    }
    Ok(())
}

/// Each account signs in with its own WebView2 profile, so sessions never mix.
pub fn profile_dir(base: std::path::PathBuf, id: &str) -> std::path::PathBuf {
    if id == "main" { base } else { base.with_file_name(format!("WebView2-{id}")) }
}

/// Accounts you've signed in to here: (id, username).
pub fn accounts() -> Vec<(String, String)> {
    let mut list: Vec<(String, String)> = read()["accounts"].as_array().into_iter().flatten().filter_map(|a| Some((a["id"].as_str()?.to_owned(), a["username"].as_str().unwrap_or("").to_owned()))).collect();
    if !list.iter().any(|(id, _)| id == "main") {
        list.insert(0, ("main".into(), String::new()));
    }
    list
}

/// Remember which username an account id is signed in as.
pub fn remember_account(id: &str, username: &str) {
    let mut list = accounts();
    match list.iter_mut().find(|(i, _)| i == id) {
        Some(a) if a.1 == username => return,
        Some(a) => a.1 = username.to_owned(),
        None => list.push((id.to_owned(), username.to_owned())),
    }
    let mut v = read();
    v["accounts"] = list.iter().map(|(id, u)| serde_json::json!({ "id": id, "username": u })).collect::<Vec<_>>().into();
    write(&v);
}

/// Drop an account from the saved list (its WebView2 profile stays on disk).
pub fn forget_account(id: &str) {
    let list: Vec<_> = accounts().into_iter().filter(|(i, _)| i != id).collect();
    let mut v = read();
    v["accounts"] = list.iter().map(|(id, u)| serde_json::json!({ "id": id, "username": u })).collect::<Vec<_>>().into();
    write(&v);
    crate::live::drop_cache(id);
}

/// Restart Lumen signed in as account `id` (a new id: Instagram's sign-in opens for it).
pub fn switch_to(id: &str) -> std::io::Result<()> {
    let mut command = std::process::Command::new(std::env::current_exe()?);
    command.args(["--account", id]);
    #[cfg(target_os = "linux")]
    if crate::linux_shared_shell() {
        command.args(["--shared-shell", "--enable-actions"]);
        if std::env::args().any(|arg| arg == "--experimental-calls") {
            command.arg("--experimental-calls");
        }
    }
    command.spawn().map(drop)
}

/// The new interface's theme (mode, base, accent, contrast); default Graphite + Orange, dark.
pub fn ink_spec() -> ui::ink::theme::Spec {
    use ui::ink::theme::{Accent, Base, Effect, Mode, SeeThrough, Spec};
    let v = read();
    let d = Spec::default();
    Spec {
        mode: match v["ink_mode"].as_str() {
            Some("light") => Mode::Light,
            _ => d.mode,
        },
        base: Base::ALL.into_iter().find(|b| Some(b.key()) == v["ink_base"].as_str()).unwrap_or(d.base),
        accent: Accent::ALL.into_iter().find(|a| Some(a.key()) == v["ink_accent"].as_str()).unwrap_or(d.accent),
        contrast: v["ink_contrast"].as_f64().map_or(d.contrast, |c| c as f32),
        // Settings can come from a newer Windows: an effect this one lacks is Solid.
        effect: crate::ink::effect::offered().find(|e| Some(e.key()) == v["ink_effect"].as_str()).unwrap_or(Effect::Solid),
        see_through: SeeThrough::ALL.into_iter().find(|s| Some(s.key()) == v["ink_see_through"].as_str()).unwrap_or(d.see_through),
    }
}

pub fn save_ink_spec(s: ui::ink::theme::Spec) {
    let mut v = read();
    v["ink_mode"] = (if s.mode == ui::ink::theme::Mode::Light { "light" } else { "dark" }).into();
    v["ink_base"] = s.base.key().into();
    v["ink_accent"] = s.accent.key().into();
    v["ink_contrast"] = (s.contrast as f64).into();
    v["ink_effect"] = s.effect.key().into();
    v["ink_see_through"] = s.see_through.key().into();
    write(&v);
}

/// Quick send: this account's picked chats, as `ink::quick_send` wrote them.
pub fn quick_send() -> Vec<serde_json::Value> {
    read()["quick_send"][account()].as_array().cloned().unwrap_or_default()
}

pub fn set_quick_send(picks: Vec<serde_json::Value>) {
    let mut v = read();
    v["quick_send"][account()] = picks.into();
    write(&v);
}

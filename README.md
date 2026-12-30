<div align="center">

<br/>

<img src=".github/assets/logo.png" alt="taqueria" width="140" />

# taqueria

**instagram for windows, drawn natively. feed, reels, stories, dms n calls in a window that stays out of ur games way**

<br/>

![Windows](https://img.shields.io/badge/windows-10%20·%2011-2b2a28?style=flat-square&labelColor=121110)
![Rust](https://img.shields.io/badge/rust-1.100-b5651d?style=flat-square&labelColor=121110&logo=rust&logoColor=white)
![GPUI](https://img.shields.io/badge/ui-gpui-6e6259?style=flat-square&labelColor=121110)
![Memory](https://img.shields.io/badge/memory-15%20to%2060%20MB-3fb950?style=flat-square&labelColor=121110)
![No Electron](https://img.shields.io/badge/electron-none-e8406c?style=flat-square&labelColor=121110)
[![Listed on Rustyard](https://rustyard.store/badge.svg)](https://rustyard.store/apps/taqueria/)

[![Download](https://img.shields.io/badge/download-taqueria--setup.exe-f3ede2?style=for-the-badge&labelColor=161412)](https://github.com/3otxe/taqueria/releases/latest) [![Ko-fi](https://img.shields.io/badge/buy%20me%20a%20coffee-ko--fi-ff5e5b?style=for-the-badge&labelColor=161412&logo=kofi&logoColor=white)](https://ko-fi.com/3otxe)

if taqueria saves ur ram a star helps more ppl find it

[website](https://taqueria.fly.dev) · [download](https://github.com/3otxe/taqueria/releases/latest) · [preview](#preview) · [features](#features) · [getting started](#getting-started) · [how it works](#how-it-works) · [keys](#keys) · [disclaimer](#disclaimer)

<br/>

<img src=".github/assets/home.png" alt="taqueria home feed" width="100%" />

</div>

> [!IMPORTANT]
> taqueria isnt made by instagram or meta n they dont endorse it. it hits the same web endpoints instagram.com uses, with ur own session. thats against instagrams terms so ur account can get restricted. read the [disclaimer](#disclaimer) before u sign in

---

## preview

<div align="center">
  <img src=".github/assets/dms.png" alt="Direct messages" width="100%" />
</div>

---

## why

instagram on a pc means a browser tab. a browser tab means a few hundred mb n ur fan spinning up next to ur game. i wanted the app not the tab. something that opens instantly, sits in the tray, rings when someone calls n never takes ram ur game needs

so taqueria is rust drawn on the gpu with [gpui](https://www.gpui.rs). no electron, no html on screen. counted the way task manager counts it, every helper process included:

| | memory |
|---|---|
| idle in the tray | ~15 mb |
| scrolling n chatting | 50 to 60 mb |
| the ceiling, video calls n startup included | never above 250 mb |

---

<div align="center">

<h2><a id="features"></a>features</h2>

<table>
  <tr>
    <td width="50%" valign="top">

#### feed n reels
- home feed with the stories tray, carousels n videos that autoplay n pause as u scroll
- reels one at a time with sound, comments next to them, download em to ur pc
- stories with the next ppl peeking in at the sides. reply, like, highlights
- explore grid, search, hashtags n places
- like, save, comment, repost n share show up instantly. if instagram says no they roll back n the toast has a retry button
- gif n sticker comments play right in the thread
- profiles keep loading as u scroll: posts, reposts, tagged
- ur stories archive, n u can make new highlights out of it
- calm feed if u want it: only photos from ppl u follow, no reels, no suggestions

#### messages
- inbox, requests n group chats with the right group photos
- text, photos, videos, voice notes, gifs n stickers. paste images straight in
- reactions, replies, edits, unsend. clicking a quote jumps to the message it answers
- replies to ur stories n reposts show what they replied to, like the phone app
- chats open instantly cuz hovering one loads it before u click
- offline? it waits. messages n likes go out by themselves when ur back
- drag a photo onto a chat to send it
- notes with their music, n u can post ur own
- windows notifications u can reply to without opening the app

    </td>
    <td width="50%" valign="top">

#### calls
- voice, video n group calls, in n out, on instagrams own calling
- a call panel above the chat. tiles shaped like each camera n a green ring on whoevers talking
- rings like a phone with windows call notification, even from the tray
- in game hotkey: <kbd>Ctrl</kbd> <kbd>Shift</kbd> <kbd>M</kbd> mutes while ur game has focus
- push to talk on any key or mouse button
- screen share in video calls, n a mic, camera n speaker picker
- pop the call out into a small window that stays on top
- call history in the chat like the phone app shows it

#### made for a gaming pc
- under 250 mb always. a watchdog trims caches before it gets close
- game mode: while a fullscreen game runs theres no popups n background checks slow down. calls still ring
- unread badge on the taskbar, n the icon flashes when a message lands
- jump list: right click the taskbar icon for home, messages, notifications or a new message
- tray icon, starts with windows, closes to tray, updates itself
- pick where the cache lives so it can sit on whatever drive has room
- system or custom accent, light, dark or follow windows
- every animation is a spring n they respect windows animation effects setting
- keyboard first: palette, j n k thru the feed, shortcuts for everything

    </td>
  </tr>
</table>

</div>

---

## getting started

### install

grab `taqueria-setup.exe` from the [latest release](https://github.com/3otxe/taqueria/releases/latest) n run it. no admin needed. it installs for ur user only, adds taqueria to the start menu n opens it. to remove it uninstall it from settings, apps like anything else. it asks if u wanna keep ur sign ins

taqueria needs microsofts webview2 runtime. windows 11 already has it. on windows 10 the setup tells u if its missing

### Linux preview (from source)

The native UI can run on a Wayland desktop with a Vulkan driver. The **offline demo** uses sample posts and chats. For live posts and photos, see the separate [experimental read-only home feed](#experimental-read-only-home-feed) below.

Install Rust through rustup, a C toolchain, `pkg-config`, and the Fontconfig and xkbcommon development packages. Then run from the repository root:

```sh
cargo run --locked -p app --features demo -- --demo
```

If rustup reports a missing manifest for a partially installed pinned toolchain, repair it or use `cargo +stable run --locked -p app --features demo -- --demo` with a current stable toolchain. Demo settings are separate and live in `${XDG_CONFIG_HOME:-$HOME/.config}/taqueria/settings-demo.json`. To show local sample photos instead of placeholders, point `LUMEN_SAMPLE_DIR` at a folder with `faces/` and `photos/` subdirectories containing JPEG or PNG files.

#### Experimental read-only home feed

Install `curl`, Python 3 with PyGObject, GTK 4 and WebKitGTK 6.0 introspection, and the GStreamer core and plugins-base development packages. Install the GStreamer playback plugins (base, good, bad, and libav) for H.264/AAC playback and AAC voice notes, then run:

```sh
cargo run --locked -p app --features linux-feed
```

This opens a separate native window for your home feed and inbox. **Home** shows captions and photos or video thumbnails, with carousel controls and a **Load older posts** button (up to 48 posts at a time). **Inbox** loads conversations only when you open it and lets you page through older messages. It does not send messages, mark them as read, or open disappearing media. Likes and other Instagram changes are off by default. Publishing posts and calls aren’t available in this build.

**Search** finds people by name or handle. Click a result or a feed author to see their profile and recent posts. **Comments** shows the top-level comments returned for a post, without a reply box. **Browse** opens Stories, Explore, and Reels previews. Stories show photographs and video thumbnails without marking frames as seen. Explore and Reels show previews and captions. **Open video** is available when Instagram returns a regular MP4 link. **Library** opens saved posts, collections, and recent activity. Saved lists can load older pages (up to 60 posts at a time). These lists are fetched only when selected, and activity isn't marked as seen.

The app shares the dedicated WebKitGTK profile with the sign-in probe below; close the probe before starting the app. Use **Sign in** if the profile has no session, or **Refresh** to reload. The offline `--demo` remains available when built with the `demo` feature.

**View photo** opens a full-size image with fit and actual-size views.

**Open video** is available on supported Home, Stories, Explore, Reels, profile, saved, and non-disappearing inbox items. **Play video** opens the clip inside Taqueria with pause, mute, seek, and replay controls. Playback never starts automatically in this window and stops when you leave the video screen. **Save MP4** won’t replace an existing file. Videos are staged locally before playback or saving, up to 256 MiB. Neither action sends an Instagram seen receipt.

For photos, **Export PNG** opens the system save dialog and won’t overwrite an existing file. It saves locally and doesn’t change anything on Instagram. In the Linux window, use **Ctrl+1** for Home, **Ctrl+2** for Inbox, **Ctrl+3** for Browse, **Ctrl+4** for Library, **Ctrl+K** for Search, **F5** to refresh Home, and **Esc** to close the photo or video screen.

#### Linux app-menu bundle

Build a user-local install bundle with `bash packaging/linux/package.sh`. It writes an archive under `target/dist/`. Extract it, then run `python3 install.py check` to verify dependencies and `python3 install.py install` to add Taqueria to your application menu. It needs Python 3.11+ and the same Linux runtimes as the source build. The launcher opens read-only; no root access is needed. `python3 install.py uninstall` removes the app files without deleting the WebKit sign-in profile or settings. The bundle targets the architecture and Linux userspace it was built on; it isn't a universal static binary.

#### Opt-in Linux actions

The default Linux preview stays read-only. To enable account changes for a single launch:

```sh
cargo run --locked -p app --features linux-feed -- --enable-actions
```

In this mode, Home and profile posts offer **Like / Unlike**. Home also offers **Save / Unsave**, Library → Saved posts offers **Remove from saved**, comments offer **Post comment**, and existing inbox conversations offer **Send message**. Text is sent only with the labeled button, not Enter. The app updates its local view after Instagram confirms the action. If a send isn't confirmed, check the conversation or post before retrying. Opening inbox conversations still does not send read receipts.

#### Windows-style interface on Linux

To run the same Classic and Ink UI code as Windows against the Linux WebKitGTK session:

```sh
cargo run --locked -p app --features linux-feed -- --shared-shell --enable-actions
# Or with the installed bundle:
~/.local/bin/taqueria --shared-shell --enable-actions
```

This is an experimental live mode, not the read-only preview. It can send read receipts, story views, typing indicators, and explicit account changes. The shared shell uses the existing feed, Reels, inbox, and profile screens and their messaging and sharing controls. GStreamer handles embedded video, audio, and voice recording. The Linux host can use the background inbox for realtime updates and otherwise polls. Desktop notifications use the freedesktop notification service; start-at-login is opt-in through Settings. If the desktop Settings portal is available, Taqueria can follow its light/dark, accent, and reduced-motion preferences. Close other Taqueria windows using the same profile first.

On desktops with a StatusNotifier host, the shared shell provides a tray icon, unread indicator, navigation, and Quit. **Keep running in the tray** minimizes rather than closes only when the tray is available. Notifications can open conversations; inline replies aren’t implemented on Linux.

To try the call bridge, add `--experimental-calls` to the shared-shell command. Calls open Instagram’s own call window next to Taqueria. Microphone or camera access requires an explicit prompt, and call shortcuts depend on the desktop’s Global Shortcuts portal. This bridge is experimental and has not been verified in a live two-party call. Desktop notifications can offer Join, Decline, and Ignore where the notification service supports actions. Screen sharing, Windows game-mode detection, and some system integrations remain unverified or unavailable on Linux. Use **Quiet mode** to turn off message pop-ups manually. The Windows installer continues to use the native Windows build.

#### Experimental Instagram sign-in probe

Linux developers can test the separate WebKitGTK session without enabling live mode in the desktop app. Install Python 3 with PyGObject and the GTK 4 and WebKitGTK 6.0 introspection packages, then run:

```sh
cargo run --locked -p net --features webkit-probe --example webkit_feed_probe
```

Sign in only in the Instagram window. The probe requests the home feed and prints a post count, not the response body. To check session persistence after it exits, repeat the command with `-- --check-only`. This will not open a login window. With the app closed, `-- --check-discovery` checks people search, the public `@instagram` profile and its posts, and a public post's comments. `-- --check-library`, `-- --check-inbox`, and `-- --check-browse` verify the live read endpoints and print only counts. `-- --check-bookmark` is a live write test: it checks the saved list before testing a private bookmark on a public post, then removes and verifies removal of that bookmark. The dedicated profile is under `${XDG_DATA_HOME:-$HOME/.local/share}/taqueria/webkit-probe`; it does not reuse your regular browser's cookies. See the [disclaimer](#disclaimer) before signing in.

### from source (Windows)

#### what u need

- windows 10 or 11, x64
- the msvc toolchain (visual studio build tools)
- rust. the exact version is pinned in `rust-toolchain.toml` n rustup grabs it on the first build

#### run it

```powershell
git clone https://github.com/3otxe/taqueria.git
cd taqueria
cargo run --release -p app
```

the first launch walks u thru signing in with instagrams real login page, adding more accounts n picking the one taqueria opens on. after that it remembers u. each account gets its own sealed session. u can replay the walkthrough anytime from more

#### build the installer

```powershell
cargo build --release -p app
cargo build --release -p setup
```

build the app first cuz the installer carries it inside. u get `target\release\taqueria-setup.exe`

---

## how it works

```
taqueria/
├── crates/
│   ├── app/       # the window n every screen: feed, reels, stories, profile, messages, calls
│   ├── ui/        # design system: tokens, type, icons, emoji, buttons. knows nothing about instagram
│   ├── motion/    # springs. interruptible, frame rate independent, honor reduced motion
│   ├── net/       # everything instagram: api calls, images, video, voice notes, toasts, tray, calls
│   ├── mock/      # shared data types n time formatting
│   └── setup/     # the one click installer n uninstaller
└── assets/        # fonts, icons, emoji
```

screens only ever talk to one trait, `DataSource`, so a screen never knows where its data comes from

**talking to instagram.** a hidden webview2 sits on a tiny page on instagram.com n makes same origin requests with ur cookies, same as the website. instagrams own web app never runs there so it costs almost nothing. images come straight from the cdn n video plays thru windows own media player

**new messages.** a second hidden page keeps instagrams chat socket open so a message or a call shows up the second its sent

**calls.** taqueria doesnt rebuild metas calling. instagrams own call page runs hidden n does the audio, video n encryption. taqueria drives it, draws the whole call ui itself n copies small video frames across. the call page closes the moment u hang up

**memory.** caches have a budget n frames get freed the moment theyre replaced. a watchdog reads the real total every 10 seconds n trims past 220 mb. in the first minute it checks every 2 seconds n trims past 180 mb, cuz startup is when instagrams hidden pages load n it climbs the fastest

---

<a id="keys"></a>

## keys

| key | does |
|---|---|
| <kbd>Ctrl</kbd> <kbd>K</kbd> | command palette |
| <kbd>/</kbd> | search |
| <kbd>N</kbd> | notifications |
| <kbd>J</kbd> <kbd>K</kbd> | next, previous post |
| <kbd>L</kbd> · <kbd>S</kbd> | like · save |
| <kbd>Ctrl</kbd> <kbd>R</kbd> · <kbd>F5</kbd> | refresh the feed |
| <kbd>Ctrl</kbd> <kbd>+</kbd> <kbd>-</kbd> <kbd>0</kbd> | zoom |
| <kbd>Ctrl</kbd> <kbd>Shift</kbd> <kbd>L</kbd> | light, dark |
| <kbd>Alt</kbd> <kbd>↑</kbd> <kbd>↓</kbd> | previous, next chat |
| <kbd>Alt</kbd> <kbd>R</kbd> · <kbd>L</kbd> · <kbd>F</kbd> | reply to · heart · forward the last message |
| <kbd>Alt</kbd> <kbd>E</kbd> | edit ur last message |
| <kbd>Ctrl</kbd> <kbd>N</kbd> | new message |
| <kbd>Ctrl</kbd> <kbd>Shift</kbd> <kbd>M</kbd> | in a call: mute, even in a game |
| <kbd>Shift</kbd> <kbd>?</kbd> · <kbd>F1</kbd> | every shortcut |
| <kbd>Esc</kbd> | close whatevers open |

---

## known rough edges

- gpui cant scale or rotate elements so a few grow animations resize instead
- the bundled apple emoji are fine for a personal build but apples license doesnt let u ship them. swap them out before u distribute anything
- calls in end to end encrypted chats are untested n group calls only got light testing
- screen share picks ur whole screen automatically n only matches windows english screen names
- tests cover the parsers n springs, not the screens

---

<div align="center">

<h2><a id="disclaimer"></a>disclaimer</h2>

taqueria is an independent unofficial client. its **not** associated with instagram, meta platforms or any of their products

it doesnt host or store anyones content. it shows what ur own account can already see on instagram.com using the same private web endpoints the website uses. thats against instagrams terms of use n instagram can restrict accounts that use it. **u use it at ur own risk**

</div>

---

## license

mit, see [LICENSE.md](LICENSE.md)

<div align="center">

<br/>

**if taqueria earned a spot in ur tray [leave a star](https://github.com/3otxe/taqueria)**

</div>

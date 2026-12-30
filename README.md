# Taqueria

Taqueria is an unofficial Instagram desktop client built in Rust with [GPUI](https://www.gpui.rs). This repository is a fork of [3otxe/taqueria](https://github.com/3otxe/taqueria). Its main changes are Linux support, improvements to messaging controls, and smoother loading and navigation in the shared desktop interface.

The fork's changes live on the [`updates` branch](https://github.com/tanmayrajk/taqueria/tree/updates). The fork's `main` is not the branch to use for the changes documented here.

> [!WARNING]
> Taqueria is not affiliated with Instagram or Meta. It uses Instagram's private web endpoints with your signed-in session. This may violate Instagram's terms of use, and Instagram can restrict your account. Endpoints can also change without notice. Use the offline demo if you want to try the interface without signing in.

## What this fork changes

Compared with the upstream revision this branch started from:

| Area | Changes |
| --- | --- |
| Linux | Adds an offline demo, a read-only live preview, and an experimental port of the shared Classic and Ink interfaces. The live session uses WebKitGTK; embedded media uses GStreamer. A user-local app-menu bundle is available to build from source. |
| Feed and media | The feed starts with skeletons instead of briefly showing old cached posts. Reels and inline videos pulse over their cover art until the first frame arrives. Portrait video no longer gets extra side padding from the decoder. Carousels keep their rounded corners while sliding, preload adjacent photos, and repaint when photos arrive. |
| Browse and activity | Explore, Saved (including individual collections), and Your Activity → Likes and Comments load additional pages as you scroll. Matching placeholders and soft reveals make new pages less abrupt. |
| Direct messages | Adds `:shortcode:` emoji completion, middle-click reply, configurable quick reactions, and a middle-click autoscroll toggle. Chat and group menus use more consistent actions; the share sheet has an aligned recipient grid and group avatars. |
| Interface details | Fixes the Notifications close animation so it doesn't briefly squeeze the page behind it. Refines post viewer and comment-panel corners and adds a setting for rounded media corners in the viewer. |

This is a snapshot-based fork, not a list of differences from upstream's latest release. It does not automatically include later upstream commits.

## Getting started

Clone the fork's branch explicitly:

```sh
git clone --branch updates https://github.com/tanmayrajk/taqueria.git
cd taqueria
```

### Linux

The source builds target a Wayland desktop with a Vulkan driver. Install Rust via rustup, a C toolchain, `pkg-config`, and Fontconfig and xkbcommon development packages. The examples use `+stable` for Linux; the repository also has a pinned toolchain in [`rust-toolchain.toml`](rust-toolchain.toml).

**Offline demo** — sample data, no Instagram login:

```sh
cargo +stable run --locked -p app --features demo -- --demo
```

**Live preview** — read-only by default. Install `curl`, Python 3 with PyGObject, GTK 4 and WebKitGTK 6.0 introspection, GStreamer core and plugins-base development packages, and the GStreamer playback plugins (base, good, bad, and libav).

```sh
cargo +stable run --locked -p app --features linux-feed
```

The preview has its own simpler layout for Home, Inbox, Browse, Library, and Search. It can view media and play supported video, but does not send messages or mark them as read by default. Add `-- --enable-actions` to opt in to the preview's supported account changes. The shared-shell UI improvements in the table above are separate from this preview.

**Shared desktop interface** — experimental live mode using the Classic and Ink interfaces. Unlike the read-only preview, this mode can send read receipts, story views, typing indicators, and explicit account changes:

```sh
cargo +stable run --locked -p app --features linux-feed -- --shared-shell --enable-actions
```

Use the app's Instagram sign-in window; the dedicated WebKitGTK profile does not reuse your normal browser's cookies. Close other Taqueria windows using the same profile before starting another mode. For an app-menu launcher, run `bash packaging/linux/package.sh` and follow the [bundle instructions](packaging/linux/README.txt).

### Windows

The fork retains the Windows app and installer source. A source build requires Windows 10 or 11 x64, MSVC Build Tools, rustup, and the Microsoft WebView2 Runtime:

```powershell
cargo run --locked --release -p app
```

The [upstream releases](https://github.com/3otxe/taqueria/releases) are upstream builds, not installers for this fork. The Windows build was not revalidated for these fork changes.

## Testing and limitations

| Check | Status |
| --- | --- |
| Linux debug build with `linux-feed` | Passed. |
| App unit tests with `linux-feed` | 32 passed; one live photo-export GUI test was skipped. |
| Networking and media tests with all `net` features | 68 passed, including pagination parsing and synthetic GStreamer playback tests. |
| Live pagination | Multiple pages were fetched from Instagram for Explore, Saved, a saved collection, Likes, and Comments. This checked the endpoints, not automated end-to-end scrolling. |
| GUI and other platforms | Loading and layout fixes were informed by Linux recordings and screenshots. There is no full automated GUI regression suite or cross-desktop test matrix. Windows builds and installer behavior were not retested. |
| Calls and desktop integration | The Linux call bridge (`--experimental-calls`) has not been verified in a live two-party call. Screen sharing and portal, tray, and notification behavior are not verified across desktop environments. Linux inline notification replies are not implemented. |

To run the same tests and build locally:

```sh
cargo +stable test --locked -p app --features linux-feed --bin app
cargo +stable test --locked -p net --all-features --lib
cargo +stable build --locked -p app --features linux-feed
```

When filing a bug, include your OS and desktop environment, the app mode you ran, and what you expected to happen. Remove account details and other personal data from logs and recordings. See [Contributing](CONTRIBUTING.md), [Accessibility](ACCESSIBILITY.md), and [Security](SECURITY.md) for more information.

## License and credits

Taqueria is distributed under the [MIT License](LICENSE). Credit for the original project goes to [3otxe/taqueria](https://github.com/3otxe/taqueria) and its contributors. The MIT license does not grant rights to third-party assets; review the bundled Apple emoji assets before distributing a build, and replace them with redistributable alternatives where needed.

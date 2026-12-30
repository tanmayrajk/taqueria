TAQUERIA — EXPERIMENTAL LINUX PREVIEW

This bundle is built for the Linux architecture named in the archive. It needs
Wayland, a Vulkan driver, curl, and Python 3.11+ with PyGObject, GTK 4 and
WebKitGTK 6.0 introspection, plus the GStreamer runtime (core, base, good,
bad, and libav plugins for video and voice notes). It is not a static or
cross-distro binary.

Check dependencies:    python3 install.py check
Install for yourself:  python3 install.py install
Remove app files:      python3 install.py uninstall

The app-menu launcher starts in read-only mode. To enable explicit write controls
for one run, use: ~/.local/bin/taqueria --enable-actions

To try the Classic/Ink interface from Windows on Linux, use:
    ~/.local/bin/taqueria --shared-shell --enable-actions
This mode can send read receipts, story views, typing indicators and account
changes. The shared shell uses desktop notifications and provides a tray icon
when the desktop has a StatusNotifier host. Add --experimental-calls to try
the WebKit call window. Microphone and camera use require confirmation, and
call shortcuts depend on the desktop portal. Live calls and screen sharing
have not been verified.

You can also run ./taqueria from this extracted directory without installing.
Uninstalling preserves the dedicated WebKit sign-in profile and user settings.
See the project README for Instagram's terms and the unofficial-client warning.

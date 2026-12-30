"""Private WebKitGTK host for Linux Taqueria (JSON lines over pipes)."""
import fcntl
import json
import os
from pathlib import Path
import sys
import threading
import time
from urllib.parse import urlsplit

ORIGIN = "https://www.instagram.com"
IDLE = ORIGIN + "/robots.txt"
LOGIN = ORIGIN + "/accounts/login/"
WORLD = "taqueria-bridge"


def call_uri(uri):
    if not isinstance(uri, str) or len(uri) > 4096 or any(ord(c) < 32 for c in uri):
        return False
    try:
        parsed = urlsplit(uri)
    except ValueError:
        return False
    return parsed.scheme == "https" and parsed.netloc == "www.instagram.com" and parsed.path.startswith("/call/")


def page_adapter(handler):
    return '''(() => {
        if (location.origin !== "https://www.instagram.com") return;
        const chrome = window.chrome || (window.chrome = {});
        if (!chrome.webview) chrome.webview = {postMessage: message =>
            window.webkit.messageHandlers[HANDLER].postMessage(message)};
    })();'''.replace("HANDLER", json.dumps(handler))


def send(**message):
    print(json.dumps(message), flush=True)


try:
    import gi

    gi.require_version("Gtk", "4.0")
    gi.require_version("WebKit", "6.0")
    from gi.repository import GLib, Gtk, WebKit
except (ImportError, ValueError):
    send(type="failed", message="This Python needs PyGObject, GTK 4 and WebKitGTK 6.0.")
    sys.exit(1)


class Host:
    def __init__(self, profile, bridge):
        os.umask(0o077)
        profile.mkdir(mode=0o700, parents=True, exist_ok=True)
        self.profile_lock = (profile / "host.lock").open("a")
        try:
            fcntl.flock(self.profile_lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            send(type="failed", message="The Taqueria WebKit profile is already open")
            sys.exit(1)
        self.session = WebKit.NetworkSession.new(str(profile / "data"), str(profile / "cache"))
        self.session.get_cookie_manager().set_persistent_storage(
            str(profile / "cookies.sqlite"), WebKit.CookiePersistentStorage.SQLITE
        )
        # Keep Instagram server-generated labels (e.g. DM pin/unpin events) in English.
        WebKit.WebContext.get_default().set_preferred_languages(["en-US", "en"])
        self.loop = GLib.MainLoop()
        self.view = WebKit.WebView(network_session=self.session)
        self.session_user = None
        self.realtime_script = None
        self.rt_view = None
        self.rt_window = None
        self.call_script = None
        self.call_view = None
        self.call_window = None
        self.call_permissions = []
        self.ring = False
        self.call_answer_devices = None
        self.window = Gtk.Window(title="Taqueria — Instagram sign-in", default_width=550, default_height=780)
        self.window.set_child(self.view)
        self.window.connect("close-request", self.close_login)
        manager = self.view.get_user_content_manager()
        manager.register_script_message_handler("taqueria", WORLD)
        manager.connect("script-message-received::taqueria", self.message)
        self.view.connect("load-changed", self.loaded)
        self.view.connect("load-failed", self.failed)
        self.view.connect("web-process-terminated", self.web_process_terminated)
        self.bridge = bridge
        self.ready = False
        self.bootstrap_reads = []
        self.logging_in = False
        self.user = None
        self.boot_reported = False
        GLib.timeout_add_seconds(25, self.startup_timeout)
        self.view.load_uri(IDLE)
        threading.Thread(target=self.read_commands, daemon=True).start()

    def startup_timeout(self):
        if not self.boot_reported:
            self.boot_reported = True
            send(type="failed", message="Instagram didn’t respond in time. Check your connection and try again.")
        return GLib.SOURCE_REMOVE

    def web_process_terminated(self, _view, _reason):
        send(type="failed", message="The WebKit web process stopped. Restart Taqueria to try again.")
        self.loop.quit()

    def close_login(self, _window):
        self.window.set_visible(False)
        self.logging_in = False
        send(type="login_closed")
        self.view.load_uri(IDLE)
        return True

    def evaluate(self, script, request_id=None):
        if not (self.view.get_uri() or "").startswith(ORIGIN + "/"):
            if request_id is not None:
                send(type="error", id=request_id, message="Not on the Instagram origin")
            return

        def done(view, result, *_):
            try:
                view.evaluate_javascript_finish(result)
            except GLib.Error:
                if request_id is not None:
                    send(type="error", id=request_id, message="WebKit could not run the request")
                else:
                    self.boot_reported = True
                    send(type="failed", message="WebKit couldn’t initialize Instagram’s request bridge.")

        guarded = "if (location.origin === " + json.dumps(ORIGIN) + ") {\n" + script + "\n} true;"
        self.view.evaluate_javascript(guarded, -1, WORLD, None, None, done, None)

    def loaded(self, _view, phase):
        if phase == WebKit.LoadEvent.STARTED:
            self.ready = False
        elif phase == WebKit.LoadEvent.FINISHED:
            if not self.logging_in and self.view.get_uri() != IDLE:
                self.boot_reported = True
                send(type="failed", message="Instagram redirected the request bridge")
            else:
                self.evaluate(self.bridge)

    def failed(self, _view, _phase, _uri, _error):
        self.ready = False
        if not self.logging_in:
            self.boot_reported = True
            send(type="failed", message="WebKit could not load Instagram. Check your connection and try again.")
        return False

    def message(self, _manager, value):
        msg = json.loads(value.to_json(0))
        if isinstance(msg, str) and msg.startswith("R ") and self.ready:
            head, _, body = msg.partition("\n")
            _, request_id, status = head.split()
            send(type="response", id=int(request_id), status=int(status), body=body)
        elif isinstance(msg, dict):
            user = msg.get("user")
            user = user if isinstance(user, str) and user.isascii() and user.isdecimal() else None
            if msg.get("type") == "ready" and self.view.get_uri() == IDLE:
                self.ready = True
                self.boot_reported = True
                if self.session_user != user:
                    self.stop_realtime()
                self.session_user = user
                send(type="ready", user=user)
                waiting, self.bootstrap_reads = self.bootstrap_reads, []
                for queued_at, cmd in waiting:
                    if user and time.monotonic() - queued_at < 15:
                        self.evaluate(cmd["script"], cmd["id"])
                    else:
                        send(type="error", id=cmd["id"], message="Instagram is not signed in or the request expired")
                GLib.idle_add(self.try_realtime)
                if self.user and user == self.user:
                    send(type="logged_in", user=user)
                self.user = None
            elif msg.get("type") == "session" and self.logging_in and user:
                self.user = user
                self.logging_in = False
                self.window.set_visible(False)
                self.view.load_uri(IDLE)

    def try_realtime(self):
        try:
            self.start_realtime()
        except (GLib.Error, TypeError, AttributeError):
            self.stop_realtime()
        return GLib.SOURCE_REMOVE

    def start_realtime(self):
        if self.rt_view is not None or self.logging_in or not (self.session_user and self.realtime_script):
            return
        manager = WebKit.UserContentManager()
        if not manager.register_script_message_handler("taqueriaRealtime", None):
            return
        manager.connect("script-message-received::taqueriaRealtime", self.realtime_message)
        # The existing hook needs to see Instagram's own WebSocket constructor.
        # This channel cannot invoke the request bridge, which lives in another world and view.
        manager.add_script(WebKit.UserScript.new(
            page_adapter("taqueriaRealtime") + "\n" + self.realtime_script,
            WebKit.UserContentInjectedFrames.TOP_FRAME,
            WebKit.UserScriptInjectionTime.START,
            [ORIGIN + "/*"], None,
        ))
        self.rt_view = WebKit.WebView(network_session=self.session, user_content_manager=manager)
        settings = self.rt_view.get_settings()
        settings.set_property("auto-load-images", False)
        settings.set_property("enable-media", False)
        settings.set_property("enable-media-stream", False)
        self.rt_view.set_is_muted(True)
        self.rt_view.connect("permission-request", self.deny_permission)
        self.rt_view.connect("decide-policy", self.realtime_policy)
        self.rt_view.connect("load-changed", self.realtime_load_changed)
        self.rt_view.connect("web-process-terminated", lambda *_: self.stop_realtime())
        self.rt_window = Gtk.Window()
        self.rt_window.set_child(self.rt_view)
        self.rt_view.load_uri(ORIGIN + "/direct/inbox/")

    def stop_realtime(self):
        window, view = self.rt_window, self.rt_view
        self.rt_window = self.rt_view = None
        if window is not None:
            window.destroy()
        if view is not None:
            send(type="rt-closed")
        if self.ring:
            self.ring = False
            self.call_answer_devices = None
            send(type="call", ringEnded=True)

    @staticmethod
    def deny_permission(_view, permission):
        permission.deny()
        return True

    @staticmethod
    def realtime_policy(_view, decision, kind):
        if kind == WebKit.PolicyDecisionType.NEW_WINDOW_ACTION:
            decision.ignore()
            return True
        if kind == WebKit.PolicyDecisionType.NAVIGATION_ACTION:
            uri = decision.get_navigation_action().get_request().get_uri()
            if not uri.startswith(ORIGIN + "/"):
                decision.ignore()
                return True
        return False

    def realtime_load_changed(self, _view, phase):
        if phase == WebKit.LoadEvent.STARTED:
            send(type="rt-closed")

    def realtime_message(self, _manager, value):
        uri = self.rt_view.get_uri() if self.rt_view is not None else None
        if not (uri or "").startswith(ORIGIN + "/direct/"):
            return
        try:
            raw = value.to_json(0)
            msg = json.loads(raw) if raw and len(raw) <= 65536 else None
        except ValueError:
            return
        if not isinstance(msg, dict):
            return
        kind = msg.get("type")
        if kind in ("rt", "rt-open", "rt-closed"):
            send(type=kind)
        elif kind == "msg":
            send(type=kind, thread=msg.get("thread"))
        elif kind == "typing":
            send(type=kind, thread=msg.get("thread"), sender=msg.get("sender"), on=msg.get("on"))
        elif kind == "presence":
            send(type=kind, people=msg.get("people"))
        elif kind == "call" and self.call_script:
            if isinstance(msg.get("ringing"), str) and self.call_view is None:
                self.ring = True
                send(type="call", ringing=msg["ringing"][:80], video=msg.get("video") is True)
            elif msg.get("ringEnded") is True:
                self.ring = False
                send(type="call", ringEnded=True)
            elif self.call_answer_devices is not None and call_uri(msg.get("open")):
                devices, self.call_answer_devices = self.call_answer_devices, None
                self.open_call(msg["open"], True, devices)

    def open_call(self, uri, start, devices):
        if not self.call_script or not self.session_user or self.logging_in or not call_uri(uri):
            send(type="call", state="failed")
            return
        self.close_call()
        self.ring = False
        try:
            self.build_call_window(uri, start, devices)
        except (TypeError, AttributeError, GLib.Error):
            self.close_call()
            send(type="call", state="failed")

    def build_call_window(self, uri, start, devices):
        manager = WebKit.UserContentManager()
        if not manager.register_script_message_handler("taqueriaCall", None):
            send(type="call", state="failed")
            return
        manager.connect("script-message-received::taqueriaCall", self.call_message)
        flags = "window.__lumenDevices = " + json.dumps(devices if isinstance(devices, dict) else {}) + ";\n"
        if start:
            flags += "if(!sessionStorage.getItem('taqueria-call-started')){sessionStorage.setItem('taqueria-call-started','1');window.__lumenStart=true;}\n"
        manager.add_script(WebKit.UserScript.new(
            page_adapter("taqueriaCall") + flags + self.call_script,
            WebKit.UserContentInjectedFrames.TOP_FRAME, WebKit.UserScriptInjectionTime.START,
            [ORIGIN + "/call/*"], None,
        ))
        view = WebKit.WebView(network_session=self.session, user_content_manager=manager)
        self.call_view = view
        view.get_settings().set_property("enable-media-stream", True)
        view.get_settings().set_property("enable-webrtc", True)
        view.get_settings().set_property("media-playback-requires-user-gesture", False)
        view.connect("permission-request", self.call_permission)
        view.connect("decide-policy", self.call_policy)
        view.connect("load-failed", self.call_failed)
        view.connect("web-process-terminated", self.call_process_terminated)
        window = self.call_window = Gtk.Window(title="Taqueria — Instagram call", default_width=740, default_height=620)
        window.set_child(view)
        window.connect("close-request", self.close_call_window)
        window.present()
        view.load_uri(uri)

    def call_policy(self, view, decision, kind):
        if kind == WebKit.PolicyDecisionType.NAVIGATION_ACTION:
            if call_uri(decision.get_navigation_action().get_request().get_uri()):
                return False
            decision.ignore()
            GLib.idle_add(self.call_process_terminated, view)
            return True
        if kind == WebKit.PolicyDecisionType.NEW_WINDOW_ACTION:
            decision.ignore()
            return True
        return False

    def call_failed(self, view, _phase, _uri, _error):
        if view is self.call_view:
            GLib.idle_add(self.call_process_terminated, view)
        return True

    def call_process_terminated(self, view=None, *_):
        if self.call_view is not None and (view is None or view is self.call_view):
            self.close_call()
            send(type="call", state="failed")
        return GLib.SOURCE_REMOVE

    def close_call_window(self, _window):
        self.close_call()
        send(type="call", state="ended")
        return True

    def close_call(self):
        window, view = self.call_window, self.call_view
        self.call_window = self.call_view = None
        pending, self.call_permissions = self.call_permissions, []
        for dialog, request in pending:
            request.deny()
            dialog.destroy()
        if view is not None:
            view.stop_loading()
            view.set_is_muted(True)
        if window is not None:
            window.destroy()

    def call_permission(self, view, request):
        window = self.call_window
        if (view is not self.call_view or window is None or not window.get_visible()
                or not call_uri(view.get_uri()) or not isinstance(request, WebKit.UserMediaPermissionRequest)
                or not (request.props.is_for_audio_device or request.props.is_for_video_device)
                or len(self.call_permissions) >= 2):
            request.deny()
            return True
        kinds = []
        if request.props.is_for_audio_device:
            kinds.append("microphone")
        if request.props.is_for_video_device:
            kinds.append("camera")
        dialog = Gtk.MessageDialog(
            transient_for=window, modal=True, buttons=Gtk.ButtonsType.YES_NO,
            text="Allow this Instagram call to use your " + " and ".join(kinds) + "?",
        )
        dialog.set_default_response(Gtk.ResponseType.NO)
        entry = (dialog, request)
        self.call_permissions.append(entry)

        def response(current, answer):
            if entry in self.call_permissions:
                self.call_permissions.remove(entry)
                if answer == Gtk.ResponseType.YES and view is self.call_view and call_uri(view.get_uri()):
                    request.allow()
                else:
                    request.deny()
            current.destroy()

        dialog.connect("response", response)
        dialog.present()
        return True

    def call_message(self, _manager, value):
        if self.call_view is None or not call_uri(self.call_view.get_uri()):
            return
        try:
            raw = value.to_json(0)
            msg = json.loads(raw) if raw and len(raw) <= 196608 else None
        except ValueError:
            return
        if not isinstance(msg, dict) or msg.get("type") != "call" or "ringing" in msg or "open" in msg:
            return
        send(**msg)

    def answer_call(self, join, devices):
        if not self.ring or self.rt_view is None or not self.call_script:
            if join:
                send(type="call", state="failed")
            return
        self.ring = False
        self.call_answer_devices = (dict(devices) if isinstance(devices, dict) else {}) if join else None
        if join:
            GLib.timeout_add_seconds(15, self.call_answer_timeout, self.call_answer_devices)
        command = "window.__lumenAnswer?.(" + json.dumps(join) + "); true;"
        self.rt_view.evaluate_javascript(command, -1, None, None, None, None)

    def call_answer_timeout(self, expected):
        if self.call_answer_devices is expected:
            self.call_answer_devices = None
            send(type="call", state="failed")
        return GLib.SOURCE_REMOVE

    def command(self, cmd):
        if cmd["type"] == "request":
            if self.ready and self.session_user and self.view.get_uri() == IDLE:
                self.evaluate(cmd["script"], cmd["id"])
            elif not self.boot_reported and not self.logging_in and cmd.get("bootstrap_read") and len(self.bootstrap_reads) < 16:
                self.bootstrap_reads.append((time.monotonic(), cmd))
            else:
                send(type="error", id=cmd["id"], message="Instagram bridge is not ready")
        elif cmd["type"] == "enable_calls":
            self.call_script = cmd["script"]
        elif cmd["type"] == "call_open":
            self.open_call(cmd["url"], cmd.get("start") is True, cmd.get("devices"))
        elif cmd["type"] == "call_close":
            self.close_call()
        elif cmd["type"] == "call_answer":
            self.answer_call(cmd.get("join") is True, cmd.get("devices", {}))
        elif cmd["type"] == "call_command" and self.call_view is not None and call_uri(self.call_view.get_uri()):
            self.call_view.evaluate_javascript(
                "if (location.origin === " + json.dumps(ORIGIN) + ") "
                "window.__lumenCall?.cmd(" + json.dumps(cmd["command"]) + "); true;",
                -1, None, None, None, None,
            )
        elif cmd["type"] == "enable_realtime":
            self.realtime_script = cmd["script"]
            self.try_realtime()
        elif cmd["type"] == "typing" and self.rt_view is not None:
            uri = self.rt_view.get_uri() or ""
            if uri.startswith(ORIGIN + "/direct/"):
                args = json.dumps(cmd["thread"]) + ", " + json.dumps(cmd["on"])
                self.rt_view.evaluate_javascript(
                    "if (location.origin === " + json.dumps(ORIGIN) + ") "
                    "window.__lumenTyping?.(" + args + "); true;", -1, None, None, None, None,
                )
        elif cmd["type"] == "login" and not self.logging_in:
            self.ready = False
            if self.call_view is not None:
                self.close_call()
                send(type="call", state="ended")
            self.stop_realtime()
            waiting, self.bootstrap_reads = self.bootstrap_reads, []
            for _, request in waiting:
                send(type="error", id=request["id"], message="Sign-in is in progress")
            self.logging_in = True
            self.view.load_uri(LOGIN)
            self.window.present()
            send(type="login_shown")
        return GLib.SOURCE_REMOVE

    def read_commands(self):
        for line in sys.stdin:
            cmd = json.loads(line)
            if cmd["type"] == "shutdown":
                break
            GLib.idle_add(self.command, cmd)
        GLib.idle_add(self.loop.quit)


if __name__ == "__main__":
    if not Gtk.init_check():
        send(type="failed", message="WebKitGTK couldn’t connect to a graphical session.")
        sys.exit(1)
    try:
        host = Host(Path(sys.argv[1]), sys.argv[2])
    except OSError:
        send(type="failed", message="Taqueria couldn’t open its local WebKit profile for writing.")
        sys.exit(1)
    host.loop.run()
    host.close_call()
    host.stop_realtime()
    host.window.destroy()

"""Offline contract tests for the WebKit host; no GTK window or Instagram account."""
import importlib.util
from pathlib import Path
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

spec = importlib.util.spec_from_file_location(
    "taqueria_webkit_host", Path(__file__).resolve().parents[1] / "src" / "webkit_host.py"
)
webkit_host = importlib.util.module_from_spec(spec)
spec.loader.exec_module(webkit_host)


class HostTest(unittest.TestCase):
    def test_call_url_stays_on_exact_instagram_call_route(self):
        self.assertTrue(webkit_host.call_uri("https://www.instagram.com/call/?ig_thread_id=42"))
        for url in (
            None, "http://www.instagram.com/call/", "https://www.instagram.com.evil.test/call/",
            "https://www.instagram.com@evil.test/call/", "https://www.instagram.com:443/call/",
            "https://www.instagram.com/direct/inbox/", "https://www.instagram.com/call/\ninvalid",
        ):
            self.assertFalse(webkit_host.call_uri(url), url)

    def test_only_bootstrap_reads_wait_for_initial_session(self):
        host = webkit_host.Host.__new__(webkit_host.Host)
        host.ready = host.boot_reported = host.logging_in = False
        host.bootstrap_reads = []
        host.evaluate = Mock()
        read = {"type": "request", "id": 1, "script": "read", "bootstrap_read": True}
        write = {"type": "request", "id": 2, "script": "write", "bootstrap_read": False}
        with patch.object(webkit_host, "send") as send:
            host.command(read)
            host.command(write)
            send.assert_called_once_with(type="error", id=2, message="Instagram bridge is not ready")
        self.assertEqual([cmd for _, cmd in host.bootstrap_reads], [read])
        host.evaluate.assert_not_called()

    def test_outgoing_call_requires_opt_in_and_signed_in_session(self):
        host = webkit_host.Host.__new__(webkit_host.Host)
        host.call_script = None
        host.session_user = "1"
        host.logging_in = False
        host.build_call_window = Mock()
        with patch.object(webkit_host, "send") as send:
            host.open_call("https://www.instagram.com/call/", True, {})
            send.assert_called_once_with(type="call", state="failed")
            host.build_call_window.assert_not_called()

    def test_incoming_call_open_requires_local_accept(self):
        host = webkit_host.Host.__new__(webkit_host.Host)
        host.rt_view = SimpleNamespace(get_uri=lambda: "https://www.instagram.com/direct/inbox/")
        host.call_script = "enabled"
        host.call_answer_devices = None
        host.open_call = Mock()
        event = SimpleNamespace(to_json=lambda _: '{"type":"call","open":"https://www.instagram.com/call/"}')
        host.realtime_message(None, event)
        host.open_call.assert_not_called()
        host.call_answer_devices = {}
        host.realtime_message(None, event)
        host.open_call.assert_called_once_with("https://www.instagram.com/call/", True, {})
        self.assertIsNone(host.call_answer_devices)


if __name__ == "__main__":
    unittest.main()

# SPDX-License-Identifier: GPL-3.0-only
# See NOTICE for the attribution requirement under GPLv3 section 7(b).
"""Local regression tests. Run cargo build and python3 -m unittest discover -s tests."""
import json
import os
from pathlib import Path
import secrets
import socket
import subprocess
import sys
import tempfile
import time
import unittest
import urllib.error
import urllib.request

ROOT = Path(__file__).resolve().parents[1]
BIN = ROOT / "target/debug/kscd"


class HttpTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.tmp = tempfile.TemporaryDirectory()
        cls.addClassCleanup(cls.tmp.cleanup)
        cls.token = secrets.token_hex(16)
        with socket.socket() as sock:
            sock.bind(("127.0.0.1", 0))
            addr = "127.0.0.1:%d" % sock.getsockname()[1]
        cls.url = "http://" + addr
        cls.env = dict(os.environ, KSC_TOKEN=cls.token, KSC_URL=cls.url, NO_PROXY="127.0.0.1")
        proc = subprocess.Popen(
            [BIN, "--bind", addr, "--fb", "/dev/null", "--key", "/dev/null"],
            env=dict(cls.env, KSCD_TOKEN=cls.token), stdout=subprocess.DEVNULL)
        cls.addClassCleanup(proc.wait, timeout=5)
        cls.addClassCleanup(proc.terminate)
        for _ in range(100):
            if proc.poll() is not None:
                raise RuntimeError("Local daemon exited early")
            try:
                with socket.create_connection(("127.0.0.1", int(addr.split(":")[1])), timeout=.1):
                    return
            except OSError:
                time.sleep(.02)
        raise RuntimeError("Local daemon did not start")

    def request(self, path, status=200, *, auth=True, body=None, **headers):
        if auth:
            headers["Authorization"] = "Bearer " + self.token
        data = None if body is None else json.dumps(body).encode()
        req = urllib.request.Request(self.url + path, data=data, headers=headers)
        try:
            resp = urllib.request.build_opener(urllib.request.ProxyHandler({})).open(req, timeout=3)
        except urllib.error.HTTPError as e:
            resp = e
        with resp:
            self.assertEqual(resp.status, status)
            return resp.read()

    def cli(self, *args):
        return subprocess.run([sys.executable, ROOT / "cli/ksc.py", *args],
                              capture_output=True, env=self.env, timeout=5)

    def test_public_ui_and_auth(self):
        for path in ["/", "/style.css", "/app.js", "/api/health"]:
            self.assertTrue(self.request(path, auth=False))
        for path in ["/api/logs", "/api/info", "/api/inspect", "/api/events", "/api/screen"]:
            self.request(path, 401, auth=False)
        self.request("/api/info", 403, Origin="https://unrelated.invalid")
        self.assertIn("input", json.loads(self.request("/api/info")))
        self.assertTrue(json.loads(self.cli("health").stdout)["ok"])

    def test_inspect_without_kindle_x11(self):
        self.request("/api/inspect", 403, Origin="https://unrelated.invalid")
        report = json.loads(self.request("/api/inspect", 503))
        self.assertFalse(report["ok"])
        result = self.cli("inspect")
        self.assertEqual(result.returncode, 1)
        self.assertIn("error", json.loads(result.stdout))

    def test_cpu_and_memory_metrics(self):
        info = json.loads(self.cli("info").stdout)
        self.assertGreaterEqual(info["cpu_percent"], 0)
        self.assertLessEqual(info["cpu_percent"], 100)
        memory = info["memory"]
        self.assertGreater(memory["total_kb"], 0)
        self.assertEqual(memory["used_kb"] + memory["available_kb"], memory["total_kb"])
        self.request("/api/events?metrics=1", 401, auth=False)

    def test_missing_framebuffer(self):
        self.request("/api/screen", 500)
        self.request("/api/screen/wait?timeout_ms=25", 503)
        out = Path(self.tmp.name) / "keep.png"
        out.write_bytes(b"original")
        self.assertNotEqual(self.cli("shot", out).returncode, 0)
        self.assertEqual(out.read_bytes(), b"original")

    def test_invalid_parameters(self):
        for query in ["scale=NaN", "scale=-1", "crop=0,0,0,1", "rotate=1"]:
            self.request("/api/screen?" + query, 400)
        self.request("/api/key", 400, body={"device": "/dev/null", "key": "home"})
        for args in [("--rotate", "13"), ("--token",), ("--bind", "--info")]:
            cmd = subprocess.run([BIN, *args], capture_output=True, timeout=2)
            self.assertEqual(cmd.returncode, 2)

    def test_diag_mode_redacts_ip(self):
        cmd = subprocess.run(
            [BIN, "--diag", "--fb", "/dev/null", "--key", "/dev/null"],
            capture_output=True, text=True, timeout=5, check=True,
        )
        data = json.loads(cmd.stdout)
        self.assertIsNone(data["ip"])
        self.assertIn("fb", data)
        self.assertIn("input", data)

    def test_log_scope_and_cli_filter(self):
        directory = Path(self.tmp.name)
        if not directory.is_relative_to("/tmp"):
            self.skipTest("Test directory outside /tmp")
        log = directory / "test.log"
        log.write_text("first\nitem 1\nignore\nitem 2\n")
        result = self.cli("logs", log, "--grep", "item", "--lines", "1")
        self.assertEqual(result.stdout, b"item 2\n")
        fifo = directory / "pipe"
        os.mkfifo(fifo)
        link = directory / "link"
        link.symlink_to("/dev/null")
        for rejected in [fifo, link, "/tmp/../etc/hosts", "/etc/hosts"]:
            self.request(f"/api/logs?path={rejected}", 400)

    @unittest.skipIf(Path("/usr/bin/browser").exists(), "Never touch a real launcher")
    def test_browser_console_off_a_kindle(self):
        state = json.loads(self.request("/api/browser-console"))
        self.assertFalse(state["available"])
        self.request("/api/browser-console", 409, body={"enabled": True})
        self.request("/api/browser-console", 401, auth=False, body={"enabled": True})
        self.request("/api/browser-console", 403, body={"enabled": True}, Origin="http://evil.example")
        self.request("/api/logs?path=browser", 400)

    def test_activity_log_records_cli_and_redacts_token(self):
        self.request("/api/logs?path=activity", 401, auth=False)
        self.cli("health")
        self.cli("info")
        data = json.loads(self.request("/api/logs?path=activity&lines=50"))
        self.assertTrue(data["ok"])
        self.assertEqual(data["path"], "activity")
        self.assertGreaterEqual(data["seq"], 2)
        lines = data["lines"]
        self.assertTrue(any("[cli] health -> ok" in line for line in lines))
        self.assertTrue(any("[cli] info -> ok" in line for line in lines))
        self.assertTrue(any("[api] auth GET /api/logs unauthorized -> err 401" in line for line in lines))
        self.assertFalse(any(self.token in line for line in lines))

        # Reading activity itself must not append a feedback-loop entry.
        before_seq = data["seq"]
        again = json.loads(self.request("/api/logs?path=activity&lines=50"))
        self.assertEqual(again["seq"], before_seq)

        # Grep and lines cap work on the activity buffer.
        filtered = json.loads(self.request("/api/logs?path=activity&grep=%5Bcli%5D+info&lines=1"))
        self.assertEqual(filtered["count"], 1)
        self.assertIn("[cli] info -> ok", filtered["lines"][0])

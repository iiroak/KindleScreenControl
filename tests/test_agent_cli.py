# SPDX-License-Identifier: GPL-3.0-only
# See NOTICE for the attribution requirement under GPLv3 section 7(b).
"""Tests for agent-friendly kscd features (settle_ms, since_bytes) and ksc CLI."""

from __future__ import annotations

import hashlib
import http.server
import io
import json
import os
from pathlib import Path
import random
import secrets
import socket
import struct
import subprocess
import sys
import tempfile
import threading
import time
import unittest
import urllib.error
import urllib.parse
import urllib.request
import zlib

try:
    from PIL import Image

    HAS_PIL = True
except ImportError:
    HAS_PIL = False

ROOT = Path(__file__).resolve().parents[1]
BIN = ROOT / "target/debug/kscd"
CLI = ROOT / "cli/ksc.py"


def _make_png(width: int, height: int, val: int = 200) -> bytes:
    """Create a tiny valid 8-bit grayscale PNG without external deps."""
    raw = b"".join(b"\x00" + bytes([val]) * width for _ in range(height))

    def chunk(kind: bytes, data: bytes) -> bytes:
        crc = zlib.crc32(kind + data) & 0xFFFFFFFF
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", crc)

    ihdr = struct.pack(">IIBBBBB", width, height, 8, 0, 0, 0, 0)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", ihdr) + chunk(b"IDAT", zlib.compress(raw)) + chunk(b"IEND", b"")


def _build_gradient_frame(width: int, height: int, seed: int = 7) -> bytearray:
    """Build a realistic noisy+structured grayscale frame so compression/downscaling matter."""
    rng = random.Random(seed)
    buf = bytearray(width * height)
    for y in range(height):
        row_off = y * width
        band = (y * 255) // max(1, height - 1)
        for x in range(width):
            checker = 30 if ((x // 32) + (y // 32)) % 2 == 0 else -30
            noise = rng.randint(-12, 12)
            v = max(0, min(255, band + checker + noise))
            buf[row_off + x] = v
    return buf


@unittest.skipUnless(sys.platform.startswith("linux"), "requires Linux fbdev")
class AgentFileTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory(prefix="ksc-files-")
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.env = dict(
            os.environ, KSC_CONFIG="config.json", KSC_SHOT_DIR=str(self.root),
            KSC_TOKEN="", KSC_URL="http://127.0.0.1:6789",
        )

    def cli(self, *args, check=True, **kwargs):
        return subprocess.run(
            [sys.executable, str(CLI), *args], cwd=self.root, env=self.env,
            capture_output=True, text=True, timeout=10, check=check, **kwargs,
        )

    def test_cleanup_only_auto_named_shots(self):
        names = ["notes.txt", "screen.png", "20261225-103025-099-abcdef12.txt"]
        for name in names:
            (self.root / name).touch()
        link = self.root / "20261225-103025-099-abcdef12.png"
        link.symlink_to("screen.png")
        for fmt in ("png", "jpg", "webp"):
            (self.root / f"20261225-103025-100-abcdef12.{fmt}").touch()
        os.utime(self.root / "20261225-103025-100-abcdef12.png", (1, 1))
        self.assertEqual(json.loads(self.cli("cleanup").stdout)["removed"], 1)
        self.assertEqual(json.loads(self.cli("cleanup", "--all").stdout)["removed"], 2)
        self.assertEqual({p.name for p in self.root.iterdir()}, {*names, link.name})

    def test_empty_shot_dir_cannot_clean_working_directory(self):
        self.env["KSC_SHOT_DIR"] = ""
        path = self.root / "20261225-103025-100-abcdef12.png"
        path.touch()
        res = self.cli("cleanup", "--all", check=False)
        self.assertNotEqual(res.returncode, 0)
        self.assertIn("KSC_SHOT_DIR", res.stderr)
        self.assertTrue(path.exists())

    def test_config_preserves_existing_parent_and_hides_whole_code(self):
        self.root.chmod(0o750)
        saved = self.cli("config", "set", "--token-stdin", input="ABCD-WXYZ\n")
        self.assertEqual(self.root.stat().st_mode & 0o777, 0o750)
        self.assertEqual((self.root / "config.json").stat().st_mode & 0o777, 0o600)
        for result in (saved, self.cli("config", "show")):
            data = json.loads(result.stdout)
            self.assertTrue(data["token_set"])
            self.assertEqual(data["token"], "***")


class AgentRealDaemonTests(unittest.TestCase):
    WIDTH = 1200
    HEIGHT = 900

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory(prefix="kscd-agent-")
        self.addCleanup(self.tmp.cleanup)
        tmp_path = Path(self.tmp.name)
        self.shot_dir = tmp_path / "shots"
        self.state_dir = tmp_path / "state"
        self.log_file = tmp_path / "app.log"
        self.log_file.write_text("boot ok\nready\n", encoding="utf-8")

        shim = tmp_path / "mock.so"
        subprocess.run(
            ["cc", "-shared", "-fPIC", "-o", shim, ROOT / "tests/mock_fb.c"],
            check=True,
        )
        self.display = tmp_path / "frame"
        self.pixels = _build_gradient_frame(self.WIDTH, self.HEIGHT, seed=7)
        self.display.write_bytes(self.pixels)

        with socket.socket() as sock:
            sock.bind(("127.0.0.1", 0))
            host, port = sock.getsockname()
        self.url = f"http://{host}:{port}"
        self.token = secrets.token_hex(12)
        self.env = dict(
            os.environ,
            KSC_URL=self.url,
            KSC_TOKEN=self.token,
            KSC_SHOT_DIR=str(self.shot_dir),
            KSC_STATE_DIR=str(self.state_dir),
            KSC_CONFIG=str(tmp_path / "nonexistent-config.json"),
            NO_PROXY="127.0.0.1",
        )
        daemon_env = dict(
            os.environ,
            LD_PRELOAD=str(shim),
            KSC_TEST_WIDTH=str(self.WIDTH),
            KSCD_TOKEN=self.token,
        )
        proc = subprocess.Popen(
            [
                BIN,
                "--bind",
                f"{host}:{port}",
                "--fb",
                self.display,
                "--key",
                "/dev/null",
                "--touch",
                "/dev/null",
            ],
            env=daemon_env,
            stdout=subprocess.DEVNULL,
        )
        self.addCleanup(proc.wait, timeout=5)
        self.addCleanup(proc.terminate)
        for _ in range(100):
            if proc.poll() is not None:
                self.fail("kscd exited early")
            try:
                with socket.create_connection((host, port), timeout=0.1):
                    return
            except OSError:
                time.sleep(0.02)
        self.fail("kscd did not start in time")

    def cli(self, *args, check=True):
        res = subprocess.run(
            [sys.executable, str(CLI), *args],
            capture_output=True,
            text=True,
            env=self.env,
            timeout=20,
        )
        if check and res.returncode != 0:
            self.fail(f"ksc {args} failed ({res.returncode}):\nstdout: {res.stdout}\nstderr: {res.stderr}")
        return res

    def api_get(self, path: str, expect_status: int = 200):
        req = urllib.request.Request(
            self.url + path,
            headers={"Authorization": f"Bearer {self.token}"},
        )
        opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))
        try:
            resp = opener.open(req, timeout=15)
        except urllib.error.HTTPError as exc:
            resp = exc
        with resp:
            self.assertEqual(resp.status, expect_status)
            return resp.read()

    def _mutate_frame(self, fill: int):
        new_buf = bytearray([fill]) * (self.WIDTH * self.HEIGHT)
        tmp = self.display.with_suffix(".next")
        tmp.write_bytes(new_buf)
        tmp.replace(self.display)
        return hashlib.sha256(new_buf).hexdigest()[:16]

    def test_doctor_info_compact_and_config_redacts_token(self):
        doc = json.loads(self.cli("doctor").stdout)
        self.assertTrue(doc["ok"])
        self.assertEqual(doc["checks"]["device"]["screen"]["width"], self.WIDTH)
        self.assertEqual(doc["checks"]["device"]["screen"]["height"], self.HEIGHT)
        self.assertFalse(doc["checks"]["screen_probe"]["white"])

        info = json.loads(self.cli("info", "--compact").stdout)
        self.assertIn("screen", info)
        self.assertIn("running_apps", info)
        self.assertNotIn("memory", info)  # compacted to memory_used_mb/total_mb

        cfg = json.loads(self.cli("config", "show").stdout)
        self.assertTrue(cfg["token_set"])
        self.assertEqual(cfg["token"], "***")
        self.assertEqual(doc["checks"]["config"]["token"], "***")

    @unittest.skipUnless(HAS_PIL, "Pillow required for preset/grid/webp tests")
    def test_snap_presets_grid_ncrop_webp_and_cleanup(self):
        full = json.loads(self.cli("snap", "--preset", "full").stdout)
        agent = json.loads(self.cli("snap", "--preset", "agent").stdout)
        fast = json.loads(self.cli("snap", "--preset", "fast").stdout)

        self.assertEqual((full["width"], full["height"]), (self.WIDTH, self.HEIGHT))
        self.assertEqual((full["screen_width"], full["screen_height"]), (self.WIDTH, self.HEIGHT))
        self.assertLessEqual(max(agent["width"], agent["height"]), 800)
        self.assertEqual((agent["screen_width"], agent["screen_height"]), (self.WIDTH, self.HEIGHT))
        self.assertLessEqual(max(fast["width"], fast["height"]), 512)
        self.assertEqual((fast["screen_width"], fast["screen_height"]), (self.WIDTH, self.HEIGHT))
        self.assertLess(agent["bytes"], full["bytes"])
        self.assertLess(fast["bytes"], agent["bytes"])

        # Grid overlay produces RGB image visually distinct from grayscale agent shot
        grid = json.loads(self.cli("snap", "--preset", "agent", "--grid").stdout)
        self.assertTrue(grid["grid"])
        with Image.open(grid["path"]) as im_grid, Image.open(agent["path"]) as im_agent:
            self.assertEqual(im_grid.mode, "RGB")
            self.assertNotEqual(im_grid.tobytes(), im_agent.convert("RGB").tobytes())

        # Normalized crop at full resolution returns exact half dimensions
        crop = json.loads(self.cli("snap", "--ncrop", "0.25,0.25,0.5,0.5", "--preset", "full").stdout)
        self.assertEqual((crop["width"], crop["height"]), (600, 450))

        # Normalized crop combined with --grid succeeds and overlays global grid lines
        crop_grid = json.loads(
            self.cli("snap", "--ncrop", "0.0,0.75,1.0,0.25", "--preset", "full", "--grid").stdout
        )
        self.assertTrue(crop_grid["grid"])
        self.assertEqual((crop_grid["width"], crop_grid["height"]), (1200, 225))
        with Image.open(crop_grid["path"]) as im_cg:
            self.assertEqual(im_cg.mode, "RGB")

        # Directly verify compute_auto_scale rounds down and _draw_grid_overlay maps global coords
        sys.path.insert(0, str(ROOT / "cli"))
        try:
            import ksc_lib  # noqa: E402
        finally:
            sys.path.remove(str(ROOT / "cli"))
        self.assertEqual(ksc_lib.compute_auto_scale(1272, 1696, 800), 0.471)
        self.assertLessEqual(int(round(1696 * ksc_lib.compute_auto_scale(1272, 1696, 800))), 800)
        blank = Image.new("L", (400, 200), 255)
        gridded = ksc_lib._draw_grid_overlay(blank, step=0.1, x_range=(0.0, 1.0), y_range=(0.75, 1.0))
        # Global y=0.80 -> (0.80 - 0.75) / 0.25 * 199 = 40 -> tinted red line
        px_at_080 = gridded.getpixel((100, 40))
        self.assertLess(px_at_080[1], px_at_080[0])
        # Global y=0.90 -> (0.90 - 0.75) / 0.25 * 199 = 119 -> tinted red line
        px_at_090 = gridded.getpixel((100, 119))
        self.assertLess(px_at_090[1], px_at_090[0])
        # Midpoint between 0.80 and 0.90 (y=0.85 -> pixel 80) stays pure white
        self.assertEqual(gridded.getpixel((100, 80)), (255, 255, 255))

        # WebP output has valid RIFF....WEBP header
        webp = json.loads(self.cli("snap", "--preset", "agent", "--format", "webp").stdout)
        self.assertEqual(webp["format"], "webp")
        raw_webp = Path(webp["path"]).read_bytes()
        self.assertEqual(raw_webp[:4], b"RIFF")
        self.assertEqual(raw_webp[8:12], b"WEBP")

        # Cleanup removes all generated temp files
        clean = json.loads(self.cli("cleanup", "--all").stdout)
        self.assertGreaterEqual(clean["removed"], 5)
        self.assertEqual(clean["remaining"], 0)

    def test_server_repaint_endpoint(self):
        req = urllib.request.Request(
            self.url + "/api/repaint",
            data=json.dumps({"home": False, "flash": True}).encode(),
            headers={
                "Authorization": f"Bearer {self.token}",
                "Content-Type": "application/json",
            },
            method="POST",
        )
        opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))
        try:
            resp = opener.open(req, timeout=10)
        except urllib.error.HTTPError as exc:
            resp = exc
        with resp:
            body = json.loads(resp.read().decode())
            self.assertIn(resp.status, (200, 501))
            if resp.status == 501:
                self.assertFalse(body["ok"])
            else:
                self.assertTrue(body["ok"])
                self.assertIsInstance(body["actions"], list)

    def test_config_set_mode_600_redaction_and_doctor_warning(self):
        cfg_path = Path(self.tmp.name) / "ksc-cfg" / "config.json"
        env = dict(self.env, KSC_CONFIG=str(cfg_path))
        env.pop("KSC_TOKEN", None)
        env.pop("KSC_URL", None)

        res = subprocess.run(
            [
                sys.executable,
                str(CLI),
                "config",
                "set",
                "--url",
                self.url,
                "--token-stdin",
                "--preset",
                "fast",
            ],
            input=self.token + "\n",
            capture_output=True,
            text=True,
            env=env,
            timeout=15,
        )
        self.assertEqual(res.returncode, 0, res.stderr)
        saved = json.loads(res.stdout)
        self.assertTrue(saved["ok"])
        self.assertTrue(saved["token_set"])
        self.assertNotIn(self.token, res.stdout)
        self.assertEqual(saved["preset"], "fast")
        self.assertEqual(saved["mode"], "0o600")
        self.assertEqual(os.stat(cfg_path).st_mode & 0o777, 0o600)
        self.assertEqual(cfg_path.parent.stat().st_mode & 0o777, 0o700)

        # doctor succeeds using saved config with no warnings about permissions
        doc_ok = subprocess.run(
            [sys.executable, str(CLI), "doctor"],
            capture_output=True,
            text=True,
            env=env,
            timeout=15,
        )
        self.assertEqual(doc_ok.returncode, 0, doc_ok.stdout)
        doc_json = json.loads(doc_ok.stdout)
        self.assertTrue(doc_json["ok"])
        self.assertFalse(any("loose permissions" in w for w in doc_json["warnings"]))

        # Loosen permissions to 0644 -> doctor must emit a warning
        os.chmod(cfg_path, 0o644)
        doc_warn = subprocess.run(
            [sys.executable, str(CLI), "doctor"],
            capture_output=True,
            text=True,
            env=env,
            timeout=15,
        )
        self.assertEqual(doc_warn.returncode, 0, doc_warn.stdout)
        warn_json = json.loads(doc_warn.stdout)
        self.assertTrue(any("loose permissions" in w for w in warn_json["warnings"]))

        # --clear-token removes token cleanly
        clr = subprocess.run(
            [sys.executable, str(CLI), "config", "set", "--clear-token"],
            capture_output=True,
            text=True,
            env=env,
            timeout=15,
        )
        self.assertEqual(clr.returncode, 0, clr.stderr)
        clr_json = json.loads(clr.stdout)
        self.assertFalse(clr_json["token_set"])
        self.assertEqual(clr_json["token"], "")

    def test_server_settle_waits_past_intermediate_frame(self):
        initial = json.loads(self.api_get("/api/screen/wait?timeout_ms=30"))
        base_hash = initial["hash"]

        hashes = []

        def writer():
            time.sleep(0.06)
            hashes.append(self._mutate_frame(111))
            time.sleep(0.14)
            hashes.append(self._mutate_frame(222))

        t = threading.Thread(target=writer, daemon=True)
        t.start()
        t0 = time.monotonic()
        resp = json.loads(
            self.api_get(f"/api/screen/wait?since={base_hash}&timeout_ms=2500&settle_ms=300&interval_ms=40")
        )
        elapsed = (time.monotonic() - t0) * 1000
        t.join(timeout=2)

        self.assertTrue(resp["changed"])
        self.assertTrue(resp["settled"])
        self.assertEqual(len(hashes), 2)
        self.assertNotEqual(resp["hash"], base_hash)
        self.assertNotEqual(resp["hash"], hashes[0])  # settled after second mutation
        self.assertGreaterEqual(elapsed, 450)  # >= 0.06 + 0.14 + 0.30

    def test_server_logs_since_bytes_and_cli_cursors(self):
        qpath = urllib.parse.quote(str(self.log_file), safe="")
        first = json.loads(self.api_get(f"/api/logs?path={qpath}&lines=20"))
        self.assertEqual(first["lines"], ["boot ok", "ready"])
        self.assertIsInstance(first["size"], int)

        # Unchanged offset returns empty lines
        empty = json.loads(self.api_get(f"/api/logs?path={qpath}&since_bytes={first['size']}"))
        self.assertEqual(empty["lines"], [])
        self.assertFalse(empty.get("truncated", False))

        # Invalid since_bytes returns 400
        self.api_get(f"/api/logs?path={qpath}&since_bytes=abc", expect_status=400)

        # Save cursor via CLI, append lines, read delta via CLI
        saved = json.loads(self.cli("logs", str(self.log_file), "--save-cursor", "t1").stdout)
        self.assertEqual(saved["mode"], "bytes")
        with self.log_file.open("a", encoding="utf-8") as fh:
            fh.write("tap handled\nerror boom\n")

        delta_txt = self.cli("logs", str(self.log_file), "--since-cursor", "t1").stdout
        self.assertEqual(delta_txt, "tap handled\nerror boom\n")

        delta_grep = self.cli("logs", str(self.log_file), "--since-cursor", "t1", "--grep", "error").stdout
        self.assertEqual(delta_grep, "error boom\n")

        # Truncate file -> server reports truncated=True
        bigger_offset = len(self.log_file.read_bytes())
        self.log_file.write_text("rotated\n", encoding="utf-8")
        trunc = json.loads(self.api_get(f"/api/logs?path={qpath}&since_bytes={bigger_offset}"))
        self.assertTrue(trunc.get("truncated"))
        self.assertEqual(trunc["lines"], ["rotated"])

    def test_act_wait_combines_settle_shot_and_log_delta(self):
        base_hash = json.loads(self.api_get("/api/screen/wait?timeout_ms=30"))["hash"]

        def trigger():
            # Allow subprocess startup + Pillow import + log cursor snapshot before mutating.
            time.sleep(0.5)
            with self.log_file.open("a", encoding="utf-8") as fh:
                fh.write("frame updated\n")
            self._mutate_frame(90)

        t = threading.Thread(target=trigger, daemon=True)
        t.start()
        res = json.loads(
            self.cli(
                "act",
                "wait",
                base_hash,
                "--wait",
                "3000",
                "--settle",
                "200",
                "--log",
                str(self.log_file),
            ).stdout
        )
        t.join(timeout=2)

        self.assertTrue(res["ok"])
        self.assertTrue(res["changed"])
        self.assertTrue(res["settled"])
        self.assertTrue(Path(res["shot"]["path"]).is_file())
        self.assertEqual(res["logs"]["mode"], "bytes")
        self.assertEqual(res["logs"]["lines"], ["frame updated"])


class AgentMockAndLegacyFallbackTests(unittest.TestCase):
    """Test act/run/key/swipe and legacy kscd fallback (no settle_ms, no size)."""

    def _start_mock_server(self, *, legacy: bool):
        state = {
            "hash_seq": 0,
            "current_hash": "h0",
            "log_lines": ["old-1", "old-2"],
            "requests": [],
            "wait_calls": 0,
        }
        png = _make_png(160, 120, 220)

        class Handler(http.server.BaseHTTPRequestHandler):
            def log_message(self, format, *args):  # noqa: A002
                pass

            def _send_json(self, obj, status=200):
                raw = json.dumps(obj).encode()
                self.send_response(status)
                self.send_header("Content-Type", "application/json")
                self.send_header("Content-Length", str(len(raw)))
                self.end_headers()
                self.wfile.write(raw)

            def do_GET(self):
                parsed = urllib.parse.urlparse(self.path)
                qs = urllib.parse.parse_qs(parsed.query)
                if parsed.path == "/api/inspect" and not legacy:
                    return self._send_json({
                        "ok": True, "source": "x11", "screen_width": 160, "screen_height": 120,
                        "windows": [{"name": "searchBar", "box": [0, 0, 160, 12], "partial": False}],
                    })
                if parsed.path == "/api/health":
                    return self._send_json({"ok": True, "version": "0.1.0" if legacy else "0.2.0"})
                if parsed.path == "/api/info":
                    return self._send_json(
                        {
                            "version": "0.1.0" if legacy else "0.2.0",
                            "fb": {"width": 160, "height": 120, "bpp": 8, "rotate": 0},
                            "input": {"touch": {"device": "/dev/input/event1"}, "supported_keys": ["power", "home"]},
                            "running_apps": ["sakurareader"],
                        }
                    )
                if parsed.path == "/api/screen":
                    self.send_response(200)
                    self.send_header("Content-Type", "image/png")
                    self.send_header("X-Frame-Hash", state["current_hash"])
                    self.send_header("X-Screen-Width", "160")
                    self.send_header("X-Screen-Height", "120")
                    self.send_header("X-Screen-White", "0")
                    self.send_header("Content-Length", str(len(png)))
                    self.end_headers()
                    self.wfile.write(png)
                    return
                if parsed.path == "/api/screen/wait":
                    state["wait_calls"] += 1
                    since = qs.get("since", [""])[0]
                    changed = since != "" and since != state["current_hash"]
                    resp = {
                        "ok": True,
                        "changed": changed,
                        "hash": state["current_hash"],
                        "elapsed_ms": 10,
                    }
                    if not legacy:
                        resp["settled"] = changed or qs.get("settle_ms", ["0"])[0] == "0"
                    return self._send_json(resp)
                if parsed.path == "/api/logs":
                    lines = list(state["log_lines"])
                    resp = {"ok": True, "path": qs.get("path", [""])[0], "count": len(lines), "lines": lines}
                    if not legacy:
                        since_b = int(qs.get("since_bytes", ["0"])[0])
                        joined = "\n".join(lines) + "\n"
                        raw_b = joined.encode()
                        resp["size"] = len(raw_b)
                        delta = raw_b[since_b:].decode().splitlines()
                        resp["lines"] = delta
                        resp["count"] = len(delta)
                    return self._send_json(resp)
                self._send_json({"ok": False}, status=404)

            def do_POST(self):
                length = int(self.headers.get("Content-Length", "0"))
                body = json.loads(self.rfile.read(length) or b"{}")
                state["requests"].append((self.path, body))
                state["hash_seq"] += 1
                if not state.get("freeze"):
                    state["current_hash"] = f"h{state['hash_seq']}"
                state["log_lines"].append(f"event-{self.path}-{state['hash_seq']}")
                if self.path == "/api/pinch":
                    return self._send_json({"ok": True})
                resp = {
                    "ok": True,
                    "changed": True,
                    "hash": state["current_hash"],
                    "elapsed_ms": 15,
                }
                if not legacy and body.get("settle_ms", 0) > 0:
                    resp["settled"] = True
                self._send_json(resp)

        srv = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        t = threading.Thread(target=srv.serve_forever, daemon=True)
        t.start()
        self.addCleanup(srv.server_close)
        self.addCleanup(srv.shutdown)
        return srv, state

    def _run_cli(self, url, tmp_dir, *args, check=True):
        env = dict(
            os.environ,
            KSC_URL=url,
            KSC_TOKEN="",
            KSC_SHOT_DIR=str(Path(tmp_dir) / "shots"),
            KSC_STATE_DIR=str(Path(tmp_dir) / "state"),
            KSC_CONFIG=str(Path(tmp_dir) / "no-cfg.json"),
            NO_PROXY="127.0.0.1",
        )
        res = subprocess.run([sys.executable, str(CLI), *args], capture_output=True, text=True, env=env, timeout=15)
        if check and res.returncode != 0:
            self.fail(f"ksc {args} failed ({res.returncode}): {res.stdout} {res.stderr}")
        return res

    def test_inspect_never_falls_back_to_screenshot(self):
        for legacy in (False, True):
            srv, _ = self._start_mock_server(legacy=legacy)
            url = f"http://127.0.0.1:{srv.server_port}"
            with self.subTest(legacy=legacy), tempfile.TemporaryDirectory() as tmp:
                res = self._run_cli(url, tmp, "inspect", check=False)
                report = json.loads(res.stdout)
                self.assertEqual(res.returncode, int(legacy))
                if legacy:
                    self.assertIn("Update", report["error"])
                else:
                    self.assertEqual(report["windows"][0]["box"], [0, 0, 160, 12])
                self.assertFalse((Path(tmp) / "shots").exists())

    def test_act_tap_swipe_key_and_run_sequence(self):
        srv, state = self._start_mock_server(legacy=False)
        url = f"http://127.0.0.1:{srv.server_port}"
        with tempfile.TemporaryDirectory() as tmp:
            tap = json.loads(
                self._run_cli(url, tmp, "act", "tap", "0.5", "0.5", "--norm", "--log", "/tmp/x.log").stdout
            )
            self.assertTrue(tap["ok"])
            self.assertTrue(tap["changed"])
            self.assertTrue(tap["settled"])
            self.assertEqual(tap["logs"]["mode"], "bytes")
            self.assertEqual(tap["logs"]["lines"], ["event-/api/tap-1"])

            swipe = json.loads(self._run_cli(url, tmp, "act", "swipe", "left", "--no-shot").stdout)
            self.assertTrue(swipe["ok"])
            self.assertEqual(state["requests"][-1][0], "/api/swipe")
            self.assertEqual(state["requests"][-1][1]["direction"], "left")

            key = json.loads(self._run_cli(url, tmp, "act", "key", "home", "--no-shot").stdout)
            self.assertTrue(key["ok"])
            self.assertEqual(state["requests"][-1][0], "/api/key")
            self.assertEqual(state["requests"][-1][1]["key"], "home")

            repaint = json.loads(
                self._run_cli(url, tmp, "repaint", "--home", "--wait", "500", "--settle", "100").stdout
            )
            self.assertTrue(repaint["ok"])
            self.assertEqual(state["requests"][-1][0], "/api/repaint")
            self.assertTrue(state["requests"][-1][1]["home"])
            self.assertTrue(state["requests"][-1][1]["flash"])
            self.assertEqual(state["requests"][-1][1]["wait_change_ms"], 500)
            self.assertEqual(state["requests"][-1][1]["settle_ms"], 100)

            steps = json.dumps(
                [
                    {"action": "tap", "nx": 0.2, "ny": 0.3},
                    {"action": "swipe", "direction": "right"},
                    {"action": "repaint", "home": True},
                    {"action": "sleep", "ms": 10},
                ]
            )
            run_out = json.loads(
                self._run_cli(url, tmp, "run", "--steps", steps, "--log", "/tmp/x.log").stdout
            )
            self.assertTrue(run_out["ok"])
            self.assertEqual(len(run_out["steps"]), 4)
            self.assertTrue(Path(run_out["final_shot"]["path"]).is_file())
            self.assertEqual(len(run_out["logs"]["lines"]), 3)

            # Verify --stop-on-no-change aborts when a waited step reports changed=False
            stop_steps = json.dumps(
                [
                    {"action": "wait", "since": state["current_hash"], "wait_change_ms": 50},
                    {"action": "key", "key": "home"},
                ]
            )
            stopped = self._run_cli(
                url,
                tmp,
                "run",
                "--steps",
                stop_steps,
                "--stop-on-no-change",
                "--no-shot",
                check=False,
            )
            self.assertEqual(stopped.returncode, 1)
            stopped_json = json.loads(stopped.stdout)
            self.assertFalse(stopped_json["ok"])
            self.assertEqual(len(stopped_json["steps"]), 1)
            self.assertFalse(stopped_json["steps"][0]["changed"])

    def test_pinch_waits_for_change_and_settle_on_current_and_legacy_daemons(self):
        for legacy in (False, True):
            with self.subTest(legacy=legacy), tempfile.TemporaryDirectory() as tmp:
                srv, state = self._start_mock_server(legacy=legacy)
                url = f"http://127.0.0.1:{srv.server_port}"
                steps = json.dumps([{"action": "pinch", "x": 40, "y": 50, "steps": 25}])
                run = self._run_cli(url, tmp, "run", "--steps", steps, "--no-shot")
                result = json.loads(run.stdout)["steps"][0]
                self.assertTrue(result["changed"])
                self.assertTrue(result["settled"])
                self.assertEqual(result["hash"], state["current_hash"])
                self.assertEqual(state["wait_calls"], 3 if legacy else 2)
                endpoint, payload = state["requests"][0]
                self.assertEqual(endpoint, "/api/pinch")
                self.assertNotIn("nx", payload)
                self.assertEqual((payload["x"], payload["y"], payload["steps"]), (40, 50, 25))

    def test_unchanged_pinch_stops_sequence_and_zero_wait_skips_polling(self):
        srv, state = self._start_mock_server(legacy=False)
        state["freeze"] = True
        url = f"http://127.0.0.1:{srv.server_port}"
        with tempfile.TemporaryDirectory() as tmp:
            steps = json.dumps([{"action": "pinch"}, {"action": "key", "key": "home"}])
            run = self._run_cli(url, tmp, "run", "--steps", steps,
                                "--no-shot", "--stop-on-no-change", check=False)
            self.assertEqual(run.returncode, 1)
            self.assertFalse(json.loads(run.stdout)["steps"][0]["changed"])
            self.assertEqual(len(state["requests"]), 1)
            self.assertEqual(state["wait_calls"], 2)
            steps = json.dumps([{"action": "pinch", "nx": 0.3, "ny": 0.7}])
            self._run_cli(url, tmp, "run", "--steps", steps, "--wait", "0", "--no-shot")
            self.assertEqual(state["wait_calls"], 2)
            payload = state["requests"][-1][1]
            self.assertEqual((payload["nx"], payload["ny"]), (0.3, 0.7))

    def test_legacy_kscd_fallback_settle_and_log_delta(self):
        srv, state = self._start_mock_server(legacy=True)
        url = f"http://127.0.0.1:{srv.server_port}"
        with tempfile.TemporaryDirectory() as tmp:
            res = json.loads(
                self._run_cli(
                    url,
                    tmp,
                    "act",
                    "tap",
                    "0.4",
                    "0.6",
                    "--norm",
                    "--settle",
                    "150",
                    "--log",
                    "/tmp/legacy.log",
                ).stdout
            )
            self.assertTrue(res["ok"])
            self.assertTrue(res["changed"])
            self.assertTrue(res["settled"])  # computed client-side
            self.assertGreaterEqual(state["wait_calls"], 1)
            self.assertEqual(res["logs"]["mode"], "lines")
            self.assertEqual(res["logs"]["lines"], ["event-/api/tap-1"])

    def test_crop_auto_scale_and_since_cursor_uses_saved_path(self):
        srv, state = self._start_mock_server(legacy=False)
        url = f"http://127.0.0.1:{srv.server_port}"
        with tempfile.TemporaryDirectory() as tmp:
            # 40x30 pixel crop with --max-dim 100 should stay at scale 1.0 (not shrink to 100/160).
            snap = json.loads(
                self._run_cli(
                    url, tmp, "snap", "--crop", "10,10,40,30", "--max-dim", "100"
                ).stdout
            )
            self.assertTrue(snap["ok"])
            self.assertEqual(snap["scale"], 1.0)

            # Save cursor for a custom log path, append a line, then omit path on --since-cursor.
            saved = json.loads(
                self._run_cli(url, tmp, "logs", "/tmp/custom.log", "--save-cursor", "c1").stdout
            )
            self.assertTrue(saved["ok"])
            self.assertEqual(saved["path"], "/tmp/custom.log")
            state["log_lines"].append("after-cursor")
            delta = json.loads(
                self._run_cli(url, tmp, "logs", "--since-cursor", "c1", "--json").stdout
            )
            self.assertTrue(delta["ok"])
            self.assertEqual(delta["path"], "/tmp/custom.log")
            self.assertEqual(delta["lines"], ["after-cursor"])


if __name__ == "__main__":
    unittest.main()

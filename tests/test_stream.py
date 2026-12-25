# SPDX-License-Identifier: GPL-3.0-only
# See NOTICE for the attribution requirement under GPLv3 section 7(b).
"""Exercise SSE and PNG delivery using a real Linux daemon and a file-backed display."""
import http.client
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
import time
import unittest
import zlib

ROOT = Path(__file__).resolve().parents[1]
WIDTH, HEIGHT = 128, 96
LIVE = "/api/screen?scale=1&live=1"


@unittest.skipUnless(sys.platform.startswith("linux"), "requires Linux fbdev")
class StreamTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory(prefix="kscd-stream-")
        self.addCleanup(tmp.cleanup)
        shim = Path(tmp.name) / "mock.so"
        subprocess.run(["cc", "-shared", "-fPIC", "-o", shim, ROOT / "tests/mock_fb.c"],
                       check=True)
        self.display = Path(tmp.name) / "frame"
        self.pixels = bytearray(random.Random(42).randbytes(WIDTH * HEIGHT))
        self.display.write_bytes(self.pixels)
        with socket.socket() as sock:
            sock.bind(("127.0.0.1", 0))
            self.addr = sock.getsockname()
        self.token = secrets.token_hex(16)
        proc = subprocess.Popen(
            [ROOT / "target/debug/kscd", "--bind", "%s:%d" % self.addr,
             "--fb", self.display, "--key", "/dev/null", "--touch", "/dev/null"],
            env=dict(os.environ, LD_PRELOAD=str(shim), KSC_TEST_WIDTH=str(WIDTH),
                     KSCD_TOKEN=self.token), stdout=subprocess.DEVNULL)
        self.addCleanup(proc.wait, timeout=5)
        self.addCleanup(proc.terminate)
        for _ in range(100):
            if proc.poll() is not None:
                self.fail("Local daemon exited early")
            try:
                self.events = self.get("/api/events")
                self.addCleanup(self.events.close)
                return
            except ConnectionRefusedError:
                time.sleep(.02)
        self.fail("Local daemon did not start")

    def get(self, path, etag=None, status=200):
        headers = {"Authorization": "Bearer " + self.token}
        if etag:
            headers["If-None-Match"] = etag
        conn = http.client.HTTPConnection(*self.addr, timeout=5)
        try:
            conn.request("GET", path, headers=headers)
            response = conn.getresponse()
            self.assertEqual(response.status, status)
            return response
        finally:
            conn.close()

    def next_hash(self, previous=None):
        if previous:
            # Atomically publish a complete frame even if SSE is polling during the write.
            tmp = self.display.with_suffix(".next")
            tmp.write_bytes(self.pixels)
            tmp.replace(self.display)
        for line in self.events:
            if line.startswith(b"data: "):
                current = json.loads(line[6:])["hash"]
                self.assertNotEqual(current, previous)
                return current
        self.fail("SSE stream closed early")

    def png(self, expected_hash, etag=None, *, path=LIVE, size=(WIDTH, HEIGHT)):
        with self.get(path, etag) as response:
            headers = response.headers
            data = response.read()
        self.assertEqual(headers["X-Frame-Hash"], expected_hash)
        self.assertTrue(headers["ETag"])
        self.assertEqual(data[:8], b"\x89PNG\r\n\x1a\n")
        self.assertEqual(struct.unpack(">II", data[16:24]), size)
        if size == (WIDTH, HEIGHT):
            self.assertNotIn("X-Frame-Rect", headers)
            self.assertNotIn("X-Frame-Base", headers)
        return headers, data

    def test_live_updates(self):
        first = self.next_hash()
        initial, full = self.png(first)
        with self.get(LIVE, initial["ETag"], 304) as unchanged:
            self.assertEqual(unchanged.read(), b"")

        changed = 23 * WIDTH + 17
        self.pixels[changed] ^= 255
        second = self.next_hash(first)
        patch, data = self.png(second, initial["ETag"], size=(1, 1))
        self.assertEqual(patch["X-Frame-Rect"], "17,23,1,1")
        self.assertEqual(patch["X-Frame-Base"], first)
        self.assertNotEqual(patch["ETag"], initial["ETag"])
        self.assertLess(len(data), len(full))
        # The only grayscale sample in a 1x1 PNG is independent of its row filter.
        image = bytearray()
        offset = 8
        while offset < len(data):
            length, kind = struct.unpack_from(">I4s", data, offset)
            if kind == b"IDAT":
                image.extend(data[offset + 8:offset + 8 + length])
            offset += length + 12
        self.assertEqual(zlib.decompress(image)[1:], bytes([self.pixels[changed]]))
        # A second viewer at the same base must receive the same update.
        _, repeated = self.png(second, initial["ETag"], size=(1, 1))
        self.assertEqual(repeated, data)

        fallback, snapshot = self.png(second, '"unknown"')
        self.assertEqual(fallback["ETag"], patch["ETag"])
        _, regular = self.png(second, initial["ETag"], path="/api/screen?scale=1")
        self.assertEqual(regular, snapshot)
        with self.get(LIVE, patch["ETag"], 304) as unchanged:
            self.assertEqual(unchanged.read(), b"")

        self.pixels.reverse()
        third = self.next_hash(second)
        _, replaced = self.png(third, patch["ETag"])
        self.assertNotEqual(replaced, snapshot)

    def test_scaled_view_and_invisible_change(self):
        half = LIVE.replace("scale=1", "scale=0.5")
        size = (WIDTH // 2, HEIGHT // 2)
        first = self.next_hash()
        native, _ = self.png(first)
        reduced, _ = self.png(first, native["ETag"], path=half, size=size)
        self.assertNotEqual(reduced["ETag"], native["ETag"])
        self.assertNotIn("X-Frame-Rect", reduced)

        # Exchange two pixels of one 2x2 area, keeping its average unchanged.
        self.pixels[0], self.pixels[1] = self.pixels[1], self.pixels[0]
        second = self.next_hash(first)
        with self.get(half, reduced["ETag"], 204) as response:
            self.assertEqual(response.read(), b"")
            self.assertEqual(response.headers["X-Frame-Base"], first)
            self.assertEqual(response.headers["X-Frame-Hash"], second)
            tag = response.headers["ETag"]
        self.assertNotEqual(tag, reduced["ETag"])
        with self.get(half, tag, 304) as response:
            self.assertEqual(response.read(), b"")

        self.pixels[-1] ^= 255
        third = self.next_hash(second)
        patch, _ = self.png(third, tag, path=half, size=(1, 1))
        self.assertEqual(patch["X-Frame-Rect"], "63,47,1,1")
        self.assertEqual(patch["X-Frame-Base"], second)
        fallback, _ = self.png(third, reduced["ETag"], path=half, size=size)
        self.assertNotIn("X-Frame-Rect", fallback)

    def test_activity_events_stream_live(self):
        with self.get("/api/events?activity=1") as stream:
            # Trigger a CLI-tagged request while the SSE stream is open.
            conn = http.client.HTTPConnection(*self.addr, timeout=5)
            try:
                conn.request(
                    "GET",
                    "/api/health",
                    headers={
                        "Authorization": "Bearer " + self.token,
                        "X-Ksc-Client": "cli",
                    },
                )
                with conn.getresponse() as resp:
                    self.assertEqual(resp.status, 200)
                    resp.read()
            finally:
                conn.close()

            deadline = time.monotonic() + 3.0
            last_event = None
            while time.monotonic() < deadline:
                raw = stream.readline()
                if not raw:
                    break
                line = raw.decode("utf-8", errors="replace").strip()
                if line.startswith("event: "):
                    last_event = line[7:]
                elif line.startswith("data: ") and last_event == "activity":
                    payload = json.loads(line[6:])["activity"]
                    self.assertEqual(payload["client"], "cli")
                    self.assertEqual(payload["action"], "health")
                    self.assertTrue(payload["ok"])
                    self.assertIn("[cli] health -> ok", payload["line"])
                    return
            self.fail("Did not receive activity SSE event")

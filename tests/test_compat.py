# SPDX-License-Identifier: GPL-3.0-only
# See NOTICE for the attribution requirement under GPLv3 section 7(b).
"""Simulated fbdev layouts for the generation 10–12 screen size range.

Pixel formats, padding, offsets and rotations are synthetic stress cases,
not measured hardware profiles. These tests exercise the native HTTP daemon,
not the ARM ABI, touch driver, physical E-Ink panel or Amazon software.
"""
import http.client
import json
import os
from pathlib import Path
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
BIN = Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target")) / "debug/kscd"

# Native width, height, fbdev rotation, one colored pixel, expected grayscale.
# The driver's rotation is already part of width x height and must not be reapplied.
CASES = [
    (600, 800, 0, b"\xa7", 167),
    (1072, 1448, 1, b"\x00\xf8", 76),           # RGB565 red
    (1264, 1680, 2, b"\x00\xff\x00", 149),     # BGR green
    (1236, 1648, 3, b"\xff\x00\x00\xff", 29),  # BGRA blue
    (1272, 1696, 0, b"\x51", 81),
    (1860, 2480, 90, b"\xca", 202),             # rotation reported in degrees
]


@unittest.skipUnless(sys.platform.startswith("linux"), "requires Linux fbdev")
class CompatibilityTests(unittest.TestCase):
    def test_framebuffer_layouts(self):
        with tempfile.TemporaryDirectory(prefix="kscd-compat-") as tmp:
            shim = Path(tmp) / "mock.so"
            subprocess.run(["cc", "-shared", "-fPIC", "-o", shim, ROOT / "tests/mock_fb.c"],
                           check=True)
            for case in CASES:
                with self.subTest(layout=case):
                    self.check_layout(shim, *case)
            # Only an explicit --rotate turns captures and taps, whatever the driver says.
            for override in (0, 90, 180, 270):
                with self.subTest(override=override):
                    self.check_layout(shim, 1236, 1648, 3, b"\x51", 81, override)

    def request(self, path, body=None):
        conn = http.client.HTTPConnection(*self.addr, timeout=10)
        try:
            conn.request("GET" if body is None else "POST", path,
                         body=None if body is None else json.dumps(body),
                         headers={"Authorization": "Bearer " + self.token,
                                  "Content-Type": "application/json"})
            with conn.getresponse() as response:
                self.assertEqual(response.status, 200)
                return response.read()
        finally:
            conn.close()

    def check_layout(self, shim, width, height, rotation, pixel, gray, override=None):
        # Display the second page with a padded stride and a nonzero xoffset.
        # A marker at its last visible pixel catches misaligned or short reads.
        bpp = len(pixel) * 8
        stride = (width + 4) * len(pixel)
        display = shim.with_name("frame")
        touch = shim.with_name("touch")
        touch.write_bytes(b"")
        with display.open("wb") as frame:
            frame.truncate(2 * height * stride)
            frame.seek(-4 * len(pixel), os.SEEK_END)
            frame.write(pixel)
        with socket.socket() as sock:
            sock.bind(("127.0.0.1", 0))
            self.addr = sock.getsockname()
        self.token = secrets.token_hex(16)
        env = dict(os.environ, LD_PRELOAD=str(shim), KSC_TEST_WIDTH=str(width),
                   KSC_TEST_BPP=str(bpp), KSC_TEST_STRIDE=str(stride), KSC_TEST_XOFFSET="1",
                   KSC_TEST_YOFFSET=str(height), KSC_TEST_ROTATE=str(rotation),
                   KSCD_TOKEN=self.token)
        with subprocess.Popen(
            [BIN, "--bind", "%s:%d" % self.addr, "--fb", display,
             "--key", "/dev/null", "--touch", touch,
             *(() if override is None else ("--rotate", str(override)))],
            env=env, stdout=subprocess.DEVNULL,
        ) as proc:
            try:
                for _ in range(100):
                    self.assertIsNone(proc.poll(), "Local daemon exited early")
                    try:
                        info = json.loads(self.request("/api/info"))
                        fb = info["fb"]
                        break
                    except ConnectionRefusedError:
                        time.sleep(.02)
                else:
                    self.fail("Local daemon did not start")
                degrees = override or 0
                self.assertEqual((fb["width"], fb["height"], fb["stride"], fb["bpp"], fb["rotate"]),
                                 (width, height, stride, bpp, degrees))
                self.assertEqual(fb["driver_rotate"], rotation * 90 if rotation < 4 else rotation)
                axes = info["input"]["touch"]
                self.assertTrue(axes["estimated_x"] and axes["estimated_y"])
                self.assertEqual((axes["max_x"], axes["max_y"]), (width - 1, height - 1))
                self.check_screen(width, height, degrees, gray, touch)
            finally:
                proc.terminate()

    def check_screen(self, width, height, degrees, gray, touch):
        size = (height, width) if degrees in (90, 270) else (width, height)
        png = self.request("/api/screen")
        self.assertEqual(struct.unpack(">II", png[16:24]), size)
        x, y = {0: (width - 1, height - 1), 90: (0, width - 1),
                180: (0, 0), 270: (height - 1, 0)}[degrees]
        crop = self.request(f"/api/screen?crop={x},{y},1,1")
        self.assertEqual(struct.unpack(">II", crop[16:24]), (1, 1))
        # The first byte is the filter type. A 1x1 crop has no neighbors.
        image = bytearray()
        pos = 8
        while pos < len(crop):
            length, tag = struct.unpack_from(">I4s", crop, pos)
            if tag == b"IDAT":
                image.extend(crop[pos + 8:pos + 8 + length])
            pos += 12 + length
        self.assertEqual(zlib.decompress(image)[1:], bytes([gray]))
        # Tapping the rotated marker must reach the original last pixel.
        result = json.loads(self.request("/api/tap", {"x": x, "y": y, "duration_ms": 10}))
        self.assertEqual((result["x"], result["y"]), (width - 1, height - 1))
        events = [ev[2:] for ev in struct.iter_unpack("@llHHi", touch.read_bytes())]
        self.assertEqual(
            events,
            [
                (1, 330, 1),
                (3, 0, width - 2),
                (3, 0, width - 1),
                (3, 1, height - 2),
                (3, 1, height - 1),
                (0, 0, 0),
                (1, 330, 0),
                (0, 0, 0),
            ],
        )

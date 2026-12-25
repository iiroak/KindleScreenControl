#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-only
"""Serve src/web with live reload and a simulated Kindle API. Requires Pillow."""
import argparse
import io
import json
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.parse import parse_qs, urlsplit

from PIL import Image, ImageDraw, ImageFont

WEB = Path(__file__).resolve().parents[1] / "src/web"
FILES = {"index.html": "text/html", "style.css": "text/css", "app.js": "text/javascript"}
INFO = dict(version="demo", firmware="5.16.2", kernel="Linux 4.9", arch="armv7l",
            ip="192.0.2.10", battery=dict(capacity=82, status="Discharging"),
            storage=dict(total_bytes=13600000000, used_bytes=5100000000, available_bytes=8500000000),
            cpu_percent=7, memory=dict(total_kb=524288, used_kb=204800, available_kb=319488),
            running_apps=["Reader"], fb=dict(width=1272, height=1696, bpp=8,
            device="/dev/fb0", id="eink", rotate=0),
            input=dict(touch=dict(name="Touch", protocol="mt_b", max_slots=2,
                                  device="/dev/input/event1"),
                       supported_keys=["home", "back", "power", "pageup", "pagedown"]))
RELOAD = b"""
<script>
let revision = REVISION;
setInterval(async () => {
  try {
    const next = await (await fetch('/revision')).json();
    if (next['index.html'] !== revision['index.html'] || next['app.js'] !== revision['app.js'])
      return location.reload();
    if (next['style.css'] !== revision['style.css'])
      document.querySelector('link[rel=stylesheet]').href='/style.css?v='+next['style.css'];
    revision = next;
  } catch {}
}, 500);
</script>
"""


def revision():
    return json.dumps({name: str((WEB / name).stat().st_mtime_ns) for name in FILES}).encode()


def screens():
    image = Image.new("L", (1272, 1696), 255)
    draw = ImageDraw.Draw(image)
    font = str(WEB.parents[1] / "ksc-ui/assets/fonts/LiberationSerif-Regular.ttf")
    for y, size, text in [(90, 32, "B I B L I O T E C A"), (600, 90, "La isla del tesoro"),
                          (750, 46, "Robert Louis Stevenson"), (1560, 32, "Vista previa · 1 %")]:
        draw.text((636, y), text, font=ImageFont.truetype(font, size), fill=0, anchor="mm")
    draw.line((480, 690, 792, 690), fill=0, width=3)
    result = {}
    for scale in (0.5, 0.75, 1):
        buf = io.BytesIO()
        image.resize((int(1272 * scale), int(1696 * scale))).save(buf, "PNG")
        result[str(scale).lstrip("0")] = buf.getvalue()
    return result


class Handler(BaseHTTPRequestHandler):
    def reply(self, data, mime="application/json", headers=None):
        self.send_response(200)
        self.send_header("Content-Type", mime)
        self.send_header("Cache-Control", "no-store")
        for key, value in (headers or {}).items():
            self.send_header(key, value)
        if data is not None:
            self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        if data is not None:
            self.wfile.write(data)

    def do_GET(self):
        url = urlsplit(self.path)
        name = url.path.lstrip("/") or "index.html"
        if name in FILES:
            rev = revision()
            data = (WEB / name).read_bytes()
            if name == "index.html":
                data = data.replace(b"</body>", RELOAD.replace(b"REVISION", rev) + b"</body>")
            self.reply(data, FILES[name] + "; charset=utf-8")
        elif name == "revision":
            self.reply(revision())
        elif name == "api/info":
            self.reply(json.dumps(INFO).encode())
        elif name == "api/logs":
            self.reply(b'{"lines":["[demo] GET /api/screen 200"]}')
        elif name == "api/screen":
            scale = parse_qs(url.query).get("scale", ["1"])[0]
            self.reply(images.get(scale, images["1"]), "image/png", {"X-Frame-Hash": "demo"})
        elif name == "api/events":
            self.reply(None, "text/event-stream")
            try:
                while True:
                    self.wfile.write(b'data: {"hash":"demo"}\n\n')
                    time.sleep(4)
            except ConnectionError:
                pass
        else:
            self.send_error(404)

    def do_POST(self):
        if self.path.startswith("/api/"):
            self.reply(b'{"ok":true,"hash":"demo"}')
        else:
            self.send_error(404)

    def log_message(self, *args):
        pass


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bind", default="127.0.0.1")
    parser.add_argument("--port", default=18763, type=int)
    args = parser.parse_args()
    images = screens()
    with ThreadingHTTPServer((args.bind, args.port), Handler) as server:
        server.serve_forever()

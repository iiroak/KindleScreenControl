# SPDX-License-Identifier: GPL-3.0-only
# See NOTICE for the attribution requirement under GPLv3 section 7(b).
"""Reusable, high-level client library for KindleScreenControl (`kscd`).

Designed for both humans and AI agents: token-efficient screenshots,
coordinate grids, E-Ink settle waiting, byte-offset log deltas,
composite single-turn actions, and graceful fallback for older `kscd`.
"""

from __future__ import annotations

import datetime as dt
import io
import json
import math
import os
from pathlib import Path
import re
import tempfile
import time
from typing import Any
import urllib.error
import urllib.parse
import urllib.request

try:
    from PIL import Image, ImageDraw, ImageFont

    HAS_PIL = True
except ImportError:  # pragma: no cover - optional dependency
    Image = None  # type: ignore[assignment]
    ImageDraw = None  # type: ignore[assignment]
    ImageFont = None  # type: ignore[assignment]
    HAS_PIL = False

DEFAULT_URL = "http://127.0.0.1:6789"
DEFAULT_PRESET = "agent"
DEFAULT_CONFIG_PATH = Path.home() / ".config" / "ksc" / "config.json"

PRESETS: dict[str, dict[str, Any]] = {
    "agent": {"max_dim": 800, "quantize": 16, "format": "png", "optimize": True},
    "fast": {"max_dim": 512, "quantize": 16, "format": "png", "optimize": True},
    "full": {"max_dim": None, "quantize": 0, "format": "png", "optimize": False},
}


def get_shot_dir() -> Path:
    raw = os.environ.get("KSC_SHOT_DIR", "/tmp/ksc-shots")
    if not raw.strip():
        raise ValueError("KSC_SHOT_DIR cannot be empty")
    return Path(raw)


def get_state_dir() -> Path:
    return Path(os.environ.get("KSC_STATE_DIR", "/tmp/ksc-state"))


def get_config_path() -> Path:
    raw = os.environ.get("KSC_CONFIG")
    return Path(raw) if raw else DEFAULT_CONFIG_PATH


def redact_token(token: str) -> str:
    return "***" if token else ""


def load_config(
    *,
    cli_url: str | None = None,
    cli_token: str | None = None,
    cli_log: str | None = None,
    cli_preset: str | None = None,
) -> dict[str, Any]:
    """Resolve configuration with priority: CLI > env > config.json > defaults."""
    cfg_path = get_config_path()
    file_cfg: dict[str, Any] = {}
    config_source = "defaults"
    if cfg_path.is_file():
        try:
            loaded = json.loads(cfg_path.read_text(encoding="utf-8"))
            if isinstance(loaded, dict):
                file_cfg = loaded
                config_source = str(cfg_path)
        except (OSError, json.JSONDecodeError):
            file_cfg = {}

    url = cli_url or os.environ.get("KSC_URL") or file_cfg.get("url") or DEFAULT_URL
    token = (
        cli_token
        if cli_token is not None
        else (os.environ.get("KSC_TOKEN") or file_cfg.get("token") or "")
    )
    default_log = (
        cli_log
        if cli_log is not None
        else (os.environ.get("KSC_LOG") or file_cfg.get("default_log") or "")
    )
    preset = (
        cli_preset
        or os.environ.get("KSC_PRESET")
        or file_cfg.get("preset")
        or DEFAULT_PRESET
    )
    if preset not in PRESETS:
        preset = DEFAULT_PRESET

    return {
        "url": str(url).rstrip("/"),
        "token": str(token),
        "default_log": str(default_log),
        "preset": str(preset),
        "config_file": str(cfg_path) if cfg_path.is_file() else None,
        "config_source": config_source,
        "pillow_available": HAS_PIL,
    }


def save_config(
    *,
    url: str | None = None,
    token: str | None = None,
    clear_token: bool = False,
    default_log: str | None = None,
    preset: str | None = None,
    path: Path | None = None,
) -> dict[str, Any]:
    """Persist CLI configuration with 0600 permissions and return a redacted summary."""
    cfg_path = path or get_config_path()
    data: dict[str, Any] = {}
    if cfg_path.is_file():
        try:
            loaded = json.loads(cfg_path.read_text(encoding="utf-8"))
            if isinstance(loaded, dict):
                data = dict(loaded)
        except (OSError, json.JSONDecodeError):
            data = {}

    if url is not None:
        data["url"] = str(url).rstrip("/")
    if clear_token:
        data.pop("token", None)
    elif token is not None:
        data["token"] = str(token)
    if default_log is not None:
        data["default_log"] = str(default_log)
    if preset is not None:
        if preset not in PRESETS:
            raise ValueError(f"unsupported preset: {preset} (expected {', '.join(PRESETS)})")
        data["preset"] = str(preset)

    # KSC_CONFIG may point into a shared directory. Preserve existing permissions.
    cfg_path.parent.mkdir(mode=0o700, parents=True, exist_ok=True)
    tmp = tempfile.NamedTemporaryFile(mode="w", encoding="utf-8", dir=cfg_path.parent, delete=False)
    try:
        with tmp:
            json.dump(data, tmp, indent=2)
            tmp.write("\n")
        os.replace(tmp.name, cfg_path)
    except BaseException:
        Path(tmp.name).unlink(missing_ok=True)
        raise

    saved_token = str(data.get("token") or "")
    return {
        "ok": True,
        "config_file": str(cfg_path),
        "url": str(data.get("url") or DEFAULT_URL),
        "token": redact_token(saved_token),
        "token_set": bool(saved_token),
        "default_log": str(data.get("default_log") or ""),
        "preset": str(data.get("preset") or DEFAULT_PRESET),
        "mode": oct(os.stat(cfg_path).st_mode & 0o777),
    }


def make_request(
    base_url: str,
    path: str,
    method: str = "GET",
    body: Any = None,
    token: str = "",
    timeout: int = 30,
    client: str | None = None,
) -> tuple[int, dict[str, str], bytes]:
    url = base_url.rstrip("/") + path
    headers: dict[str, str] = {"X-Ksc-Client": client or os.environ.get("KSC_CLIENT") or "cli"}
    data = None
    if token:
        headers["Authorization"] = f"Bearer {token}"
    if body is not None:
        data = json.dumps(body, allow_nan=False).encode("utf-8")
        headers["Content-Type"] = "application/json"
    req = urllib.request.Request(url, data=data, headers=headers, method=method)
    try:
        with urllib.request.urlopen(req, timeout=timeout) as resp:
            return resp.status, dict(resp.headers.items()), resp.read()
    except urllib.error.HTTPError as e:
        return e.code, dict(e.headers.items()), e.read()


def _header(headers: dict[str, str], name: str) -> str:
    target = name.lower()
    for k, v in headers.items():
        if k.lower() == target:
            return v
    return ""


def _parse_json_bytes(data: bytes) -> dict[str, Any]:
    text = data.decode("utf-8", errors="replace")
    try:
        obj = json.loads(text)
        return obj if isinstance(obj, dict) else {"ok": False, "raw": obj}
    except json.JSONDecodeError:
        return {"ok": False, "error": text.strip() or "invalid JSON response"}


def parse_ncrop(raw: str) -> tuple[float, float, float, float]:
    parts = [p.strip() for p in raw.split(",")]
    if len(parts) != 4:
        raise ValueError("ncrop must be nx,ny,nw,nh")
    nx, ny, nw, nh = (float(p) for p in parts)
    if not (0.0 <= nx < 1.0 and 0.0 <= ny < 1.0 and nw > 0.0 and nh > 0.0):
        raise ValueError("ncrop values must satisfy 0<=nx,ny<1 and nw,nh>0")
    return nx, ny, nw, nh


def ncrop_to_pixels(
    ncrop: tuple[float, float, float, float], width: int, height: int
) -> tuple[int, int, int, int]:
    nx, ny, nw, nh = ncrop
    x = max(0, min(width - 1, int(round(nx * width))))
    y = max(0, min(height - 1, int(round(ny * height))))
    w = max(1, min(width - x, int(round(nw * width))))
    h = max(1, min(height - y, int(round(nh * height))))
    return x, y, w, h


def compute_auto_scale(width: int, height: int, max_dim: int | None) -> float:
    if not max_dim or width <= 0 or height <= 0:
        return 1.0
    longest = max(width, height)
    if longest <= max_dim:
        return 1.0
    scale = math.floor((max_dim / float(longest)) * 1000.0) / 1000.0
    return max(0.1, min(2.0, scale))


def _quantize_grayscale(img: "Image.Image", levels: int) -> "Image.Image":
    if levels <= 1 or levels >= 256:
        return img
    step = 255.0 / (levels - 1)
    lut = [int(round(round(i / step) * step)) for i in range(256)]
    return img.convert("L").point(lut)


def _clamp_norm_range(rng: tuple[float, float]) -> tuple[float, float]:
    lo = max(0.0, min(1.0, float(rng[0])))
    hi = max(0.0, min(1.0, float(rng[1])))
    if hi <= lo:
        return 0.0, 1.0
    return lo, hi


def _draw_grid_overlay(
    img: "Image.Image",
    step: float = 0.1,
    label_step: float | None = None,
    x_range: tuple[float, float] = (0.0, 1.0),
    y_range: tuple[float, float] = (0.0, 1.0),
) -> "Image.Image":
    """Draw a normalized (0.0..1.0) coordinate grid directly onto the image.

    When x_range/y_range reflect a cropped region, lines and labels keep their
    global normalized coordinates so ``--norm`` taps stay aligned.
    """
    step = max(0.05, min(0.5, float(step)))
    if label_step is None:
        label_step = step if min(img.size) >= 360 else max(step, 0.2)
    x0, x1 = _clamp_norm_range(x_range)
    y0, y1 = _clamp_norm_range(y_range)
    x_span = x1 - x0
    y_span = y1 - y0

    rgb = img.convert("RGB")
    overlay = Image.new("RGBA", rgb.size, (0, 0, 0, 0))
    draw = ImageDraw.Draw(overlay)
    w, h = rgb.size
    font = ImageFont.load_default()

    idx = 1
    while True:
        val = round(idx * step, 4)
        if val >= 0.999:
            break
        is_major = abs((val * 10) % 2) < 1e-3 or abs(step - 0.25) < 1e-3
        color = (220, 40, 40, 150 if is_major else 85)
        show_label = abs((val / label_step) - round(val / label_step)) < 0.05
        label = f"{val:.2f}".rstrip("0").rstrip(".")

        if x0 + 1e-4 < val < x1 - 1e-4:
            x = int(round(((val - x0) / x_span) * (w - 1)))
            draw.line([(x, 0), (x, h - 1)], fill=color, width=1)
            if show_label:
                # Top edge label with subtle white halo for E-Ink readability
                tx = min(max(2, x + 2), max(2, w - 26))
                draw.rectangle([tx - 1, 1, tx + len(label) * 6 + 2, 13], fill=(255, 255, 255, 210))
                draw.text((tx, 2), label, fill=(200, 20, 20, 255), font=font)

        if y0 + 1e-4 < val < y1 - 1e-4:
            y = int(round(((val - y0) / y_span) * (h - 1)))
            draw.line([(0, y), (w - 1, y)], fill=color, width=1)
            if show_label:
                # Left edge label
                ty = min(max(14, y + 2), max(14, h - 14))
                draw.rectangle([1, ty - 1, len(label) * 6 + 4, ty + 11], fill=(255, 255, 255, 210))
                draw.text((3, ty), label, fill=(200, 20, 20, 255), font=font)
        idx += 1

    # Subtle crosshairs at major intersections for precise aiming
    ix = 2
    while True:
        vx = round(ix * step, 4)
        if vx >= 0.999:
            break
        if x0 + 1e-4 < vx < x1 - 1e-4:
            cx = int(round(((vx - x0) / x_span) * (w - 1)))
            iy = 2
            while True:
                vy = round(iy * step, 4)
                if vy >= 0.999:
                    break
                if y0 + 1e-4 < vy < y1 - 1e-4:
                    cy = int(round(((vy - y0) / y_span) * (h - 1)))
                    draw.line([(cx - 4, cy), (cx + 4, cy)], fill=(20, 120, 220, 180), width=1)
                    draw.line([(cx, cy - 4), (cx, cy + 4)], fill=(20, 120, 220, 180), width=1)
                iy += 2
        ix += 2

    return Image.alpha_composite(rgb.convert("RGBA"), overlay).convert("RGB")


def process_image_bytes(
    png_bytes: bytes,
    *,
    max_dim: int | None = None,
    quantize: int = 0,
    grid: bool = False,
    grid_step: float = 0.1,
    grid_x_range: tuple[float, float] = (0.0, 1.0),
    grid_y_range: tuple[float, float] = (0.0, 1.0),
    fmt: str = "png",
    optimize: bool = False,
) -> tuple[bytes, int, int, str]:
    """Optionally resize, quantize, draw grid, and re-encode a PNG screenshot."""
    fmt = fmt.lower()
    if fmt == "jpg":
        fmt = "jpeg"
    if fmt not in ("png", "webp", "jpeg"):
        raise ValueError(f"unsupported image format: {fmt}")

    needs_pil = (
        grid
        or fmt != "png"
        or quantize > 0
        or optimize
        or max_dim is not None
    )
    if not HAS_PIL:
        if grid or fmt != "png":
            raise RuntimeError(
                f"Pillow is required for --grid / --format {fmt}. Install pillow or omit those flags."
            )
        # Parse PNG IHDR width/height directly when Pillow is absent.
        if len(png_bytes) >= 24 and png_bytes[:8] == b"\x89PNG\r\n\x1a\n":
            w = int.from_bytes(png_bytes[16:20], "big")
            h = int.from_bytes(png_bytes[20:24], "big")
        else:
            w, h = 0, 0
        return png_bytes, w, h, "png"

    if not needs_pil:
        if len(png_bytes) >= 24 and png_bytes[:8] == b"\x89PNG\r\n\x1a\n":
            w = int.from_bytes(png_bytes[16:20], "big")
            h = int.from_bytes(png_bytes[20:24], "big")
        else:
            w, h = 0, 0
        return png_bytes, w, h, "png"

    with Image.open(io.BytesIO(png_bytes)) as src:
        img: Image.Image = src.convert("L")
        if max_dim and max(img.size) > max_dim:
            ratio = max_dim / float(max(img.size))
            new_size = (
                max(1, int(round(img.width * ratio))),
                max(1, int(round(img.height * ratio))),
            )
            img = img.resize(new_size, Image.Resampling.LANCZOS)

        if quantize > 0:
            img = _quantize_grayscale(img, quantize)

        if grid:
            img = _draw_grid_overlay(
                img, step=grid_step, x_range=grid_x_range, y_range=grid_y_range
            )

        out = io.BytesIO()
        if fmt == "png":
            if not grid and quantize > 0 and quantize <= 16:
                # Indexed grayscale palette is compact and lossless for 4-bit E-Ink.
                img = img.convert("P", palette=Image.Palette.ADAPTIVE, colors=quantize)
            img.save(out, format="PNG", optimize=optimize)
        elif fmt == "webp":
            img.save(out, format="WEBP", quality=82, method=4)
        else:
            img.convert("RGB").save(out, format="JPEG", quality=85, optimize=True)
        return out.getvalue(), img.width, img.height, fmt


def auto_shot_path(frame_hash: str, fmt: str = "png") -> Path:
    shot_dir = get_shot_dir()
    shot_dir.mkdir(mode=0o700, parents=True, exist_ok=True)
    ts = dt.datetime.now().strftime("%Y%m%d-%H%M%S-%f")[:-3]
    short_hash = re.sub(r"[^a-zA-Z0-9]", "", frame_hash)[:8] or "frame"
    ext = "jpg" if fmt == "jpeg" else fmt
    return shot_dir / f"{ts}-{short_hash}.{ext}"


def compute_line_delta(before_lines: list[str], after_lines: list[str]) -> list[str]:
    """Best-effort client-side log suffix diff for older kscd without since_bytes."""
    if not before_lines:
        return after_lines
    max_overlap = min(len(before_lines), len(after_lines))
    for k in range(max_overlap, 0, -1):
        if before_lines[-k:] == after_lines[:k]:
            return after_lines[k:]
    # If overlap wasn't at prefix, search backwards for the last occurrence of the full suffix.
    anchor = before_lines[-min(3, len(before_lines)) :]
    for i in range(len(after_lines) - len(anchor), -1, -1):
        if after_lines[i : i + len(anchor)] == anchor:
            return after_lines[i + len(anchor) :]
    return after_lines


def save_named_cursor(name: str, cursor: dict[str, Any]) -> Path:
    safe = re.sub(r"[^a-zA-Z0-9_.-]", "_", name)
    state_dir = get_state_dir()
    state_dir.mkdir(parents=True, exist_ok=True)
    p = state_dir / f"cursor-{safe}.json"
    p.write_text(json.dumps(cursor), encoding="utf-8")
    return p


def load_named_cursor(name: str) -> dict[str, Any]:
    safe = re.sub(r"[^a-zA-Z0-9_.-]", "_", name)
    p = get_state_dir() / f"cursor-{safe}.json"
    if not p.is_file():
        raise FileNotFoundError(f"cursor '{name}' not found at {p}")
    return json.loads(p.read_text(encoding="utf-8"))


class KscClient:
    """Stateful HTTP client wrapping KindleScreenControl REST API."""

    def __init__(self, url: str, token: str = ""):
        self.url = url.rstrip("/")
        self.token = token
        self._info_cache: dict[str, Any] | None = None

    def request(
        self,
        path: str,
        method: str = "GET",
        body: Any = None,
        timeout: int = 30,
    ) -> tuple[int, dict[str, str], bytes]:
        return make_request(
            self.url, path, method=method, body=body, token=self.token, timeout=timeout
        )

    def health(self, timeout: int = 5) -> tuple[int, dict[str, Any]]:
        code, _, data = self.request("/api/health", timeout=timeout)
        return code, _parse_json_bytes(data)

    def info(self, *, refresh: bool = False, timeout: int = 10) -> tuple[int, dict[str, Any]]:
        if self._info_cache is not None and not refresh:
            return 200, self._info_cache
        code, _, data = self.request("/api/info", timeout=timeout)
        parsed = _parse_json_bytes(data)
        if code == 200:
            self._info_cache = parsed
        return code, parsed

    def inspect(self) -> tuple[int, dict[str, Any]]:
        """Read Kindle X11 window metadata without requesting any pixels."""
        code, _, data = self.request("/api/inspect", timeout=5)
        if code == 404:
            return code, {"ok": False, "error": "This kscd lacks /api/inspect. Update the daemon."}
        return code, _parse_json_bytes(data)

    def screen_dimensions(self, rotate: int | None = None) -> tuple[int, int] | None:
        code, info = self.info()
        if code != 200:
            return None
        fb = info.get("fb")
        if not isinstance(fb, dict):
            return None
        w = fb.get("width")
        h = fb.get("height")
        if not isinstance(w, int) or not isinstance(h, int) or w <= 0 or h <= 0:
            return None
        eff_rot = fb.get("rotate", 0) if rotate is None else rotate
        if eff_rot in (90, 270):
            return h, w
        return w, h

    def capture(
        self,
        *,
        output: str | Path | None = None,
        preset: str | None = None,
        scale: float | None = None,
        max_dim: int | None = None,
        rotate: int | None = None,
        crop: str | None = None,
        ncrop: str | None = None,
        invert: bool = False,
        grid: bool = False,
        grid_step: float = 0.1,
        fmt: str | None = None,
        quantize: int | None = None,
        optimize: bool | None = None,
    ) -> dict[str, Any]:
        p_cfg = PRESETS.get(preset or DEFAULT_PRESET, PRESETS[DEFAULT_PRESET]) if preset else None
        eff_max_dim = max_dim if max_dim is not None else (p_cfg["max_dim"] if p_cfg else None)
        eff_quantize = quantize if quantize is not None else (p_cfg["quantize"] if p_cfg else 0)
        eff_fmt = fmt or (p_cfg["format"] if p_cfg else "png")
        eff_optimize = optimize if optimize is not None else (p_cfg["optimize"] if p_cfg else False)

        eff_crop = crop
        grid_x_range: tuple[float, float] = (0.0, 1.0)
        grid_y_range: tuple[float, float] = (0.0, 1.0)
        native_dims = self.screen_dimensions(rotate=rotate)
        dims = native_dims
        if ncrop:
            parsed = parse_ncrop(ncrop)
            if not dims:
                raise RuntimeError("cannot resolve --ncrop without framebuffer dimensions from /api/info")
            px, py, pw, ph = ncrop_to_pixels(parsed, dims[0], dims[1])
            eff_crop = f"{px},{py},{pw},{ph}"
            grid_x_range = (px / float(dims[0]), (px + pw) / float(dims[0]))
            grid_y_range = (py / float(dims[1]), (py + ph) / float(dims[1]))
            target_w, target_h = pw, ph
        elif crop and dims:
            target_w, target_h = dims
            parts = [p.strip() for p in crop.split(",")]
            if len(parts) == 4:
                try:
                    px, py, pw, ph = (int(p) for p in parts)
                    if dims[0] > 0 and dims[1] > 0 and pw > 0 and ph > 0:
                        grid_x_range = (px / float(dims[0]), (px + pw) / float(dims[0]))
                        grid_y_range = (py / float(dims[1]), (py + ph) / float(dims[1]))
                        target_w, target_h = pw, ph
                except ValueError:
                    pass
        elif dims:
            target_w, target_h = dims
        else:
            target_w, target_h = 0, 0

        if scale is not None:
            eff_scale = scale
        elif eff_max_dim and target_w and target_h:
            eff_scale = compute_auto_scale(target_w, target_h, eff_max_dim)
        else:
            eff_scale = 1.0

        q: dict[str, str] = {"scale": str(eff_scale)}
        if rotate is not None:
            q["rotate"] = str(rotate)
        if eff_crop:
            q["crop"] = eff_crop
        if invert:
            q["invert"] = "1"

        path = "/api/screen?" + urllib.parse.urlencode(q)
        code, headers, data = self.request(path, timeout=30)
        if code != 200:
            raise RuntimeError(data.decode("utf-8", errors="replace") or f"HTTP {code}")
        if not data.startswith(b"\x89PNG\r\n\x1a\n"):
            raise RuntimeError("response is not a PNG screenshot")

        frame_hash = _header(headers, "X-Frame-Hash")
        screen_w = _header(headers, "X-Screen-Width")
        screen_h = _header(headers, "X-Screen-Height")
        white_hdr = _header(headers, "X-Screen-White")

        processed, out_w, out_h, out_fmt = process_image_bytes(
            data,
            max_dim=eff_max_dim,
            quantize=eff_quantize,
            grid=grid,
            grid_step=grid_step,
            grid_x_range=grid_x_range,
            grid_y_range=grid_y_range,
            fmt=eff_fmt,
            optimize=eff_optimize,
        )

        out_path = Path(output) if output else auto_shot_path(frame_hash, out_fmt)
        out_path.parent.mkdir(parents=True, exist_ok=True)
        out_path.write_bytes(processed)

        return {
            "ok": True,
            "path": str(out_path),
            "bytes": len(processed),
            "raw_bytes": len(data),
            "width": out_w,
            "height": out_h,
            "screen_width": native_dims[0] if native_dims else (int(screen_w) if screen_w.isdigit() else None),
            "screen_height": native_dims[1] if native_dims else (int(screen_h) if screen_h.isdigit() else None),
            "scale": eff_scale,
            "hash": frame_hash,
            "white": white_hdr == "1",
            "grid": grid,
            "format": out_fmt,
        }

    def wait_settle(
        self,
        *,
        since: str = "",
        timeout_ms: int = 5000,
        settle_ms: int = 0,
        interval_ms: int = 100,
    ) -> tuple[int, dict[str, Any]]:
        """Wait for frame change and optional E-Ink settle, falling back client-side on old kscd."""
        started = time.monotonic()
        q: dict[str, str] = {
            "timeout_ms": str(timeout_ms),
            "interval_ms": str(interval_ms),
        }
        if since:
            q["since"] = since
        if settle_ms > 0:
            q["settle_ms"] = str(settle_ms)

        path = "/api/screen/wait?" + urllib.parse.urlencode(q)
        code, _, data = self.request(path, timeout=max(30, timeout_ms // 1000 + 15))
        resp = _parse_json_bytes(data)
        if code != 200 or settle_ms <= 0 or "settled" in resp:
            return code, resp

        # Legacy kscd fallback: server detected first change but does not support settle_ms.
        changed = bool(resp.get("changed"))
        current_hash = str(resp.get("hash", ""))
        if not changed or not current_hash:
            resp["settled"] = False
            return code, resp

        deadline = started + timeout_ms / 1000.0
        while True:
            remaining_ms = int((deadline - time.monotonic()) * 1000)
            if remaining_ms <= 0:
                resp["settled"] = False
                resp["elapsed_ms"] = int((time.monotonic() - started) * 1000)
                return code, resp
            step_ms = min(settle_ms, remaining_ms)
            pq = urllib.parse.urlencode(
                {
                    "since": current_hash,
                    "timeout_ms": str(step_ms),
                    "interval_ms": str(interval_ms),
                }
            )
            pcode, _, pdata = self.request(f"/api/screen/wait?{pq}", timeout=max(15, step_ms // 1000 + 10))
            presp = _parse_json_bytes(pdata)
            if pcode != 200:
                return pcode, presp
            if not presp.get("changed"):
                # Stable for step_ms; settled if we had at least settle_ms available.
                resp["changed"] = True
                resp["settled"] = step_ms >= settle_ms
                resp["hash"] = str(presp.get("hash") or current_hash)
                resp["elapsed_ms"] = int((time.monotonic() - started) * 1000)
                return 200, resp
            current_hash = str(presp.get("hash") or current_hash)

    def logs(
        self,
        path: str,
        *,
        lines: int = 80,
        grep: str = "",
        since_bytes: int | None = None,
    ) -> tuple[int, dict[str, Any]]:
        q: dict[str, str] = {"path": path, "lines": str(lines)}
        if grep:
            q["grep"] = grep
        if since_bytes is not None:
            q["since_bytes"] = str(since_bytes)
        code, _, data = self.request("/api/logs?" + urllib.parse.urlencode(q), timeout=15)
        return code, _parse_json_bytes(data)

    def snapshot_log(self, path: str) -> dict[str, Any] | None:
        code, resp = self.logs(path, lines=20)
        if code != 200:
            return {"mode": "error", "path": path, "error": resp.get("error", f"HTTP {code}")}
        if isinstance(resp.get("size"), int):
            return {"mode": "bytes", "path": path, "size": resp["size"]}
        return {"mode": "lines", "path": path, "tail": list(resp.get("lines", []))}

    def read_log_delta(
        self,
        path: str,
        cursor: dict[str, Any] | None,
        *,
        max_lines: int = 40,
        grep: str = "",
    ) -> dict[str, Any]:
        if cursor and cursor.get("mode") == "bytes":
            code, resp = self.logs(
                path, lines=max_lines, grep=grep, since_bytes=int(cursor["size"])
            )
            if code != 200:
                return {"ok": False, "path": path, "error": resp.get("error", f"HTTP {code}")}
            return {
                "ok": True,
                "path": path,
                "mode": "bytes",
                "count": resp.get("count", len(resp.get("lines", []))),
                "lines": resp.get("lines", []),
                "size": resp.get("size"),
                "truncated": bool(resp.get("truncated", False)),
            }

        # Fallback: line suffix comparison (older kscd or dmesg)
        fetch_lines = min(2000, max_lines + 40)
        code, resp = self.logs(path, lines=fetch_lines)
        if code != 200:
            return {"ok": False, "path": path, "error": resp.get("error", f"HTTP {code}")}
        after = list(resp.get("lines", []))
        before = list(cursor.get("tail", [])) if cursor and cursor.get("mode") == "lines" else []
        delta = compute_line_delta(before, after) if before else after
        if grep:
            delta = [line for line in delta if grep in line]
        delta = delta[-max_lines:]
        return {
            "ok": True,
            "path": path,
            "mode": "lines",
            "count": len(delta),
            "lines": delta,
        }

    def post_action(
        self, endpoint: str, payload: dict[str, Any], timeout: int = 80
    ) -> tuple[int, dict[str, Any]]:
        code, _, data = self.request(endpoint, method="POST", body=payload, timeout=timeout)
        return code, _parse_json_bytes(data)


def compact_info(info: dict[str, Any]) -> dict[str, Any]:
    fb = info.get("fb") or {}
    mem = info.get("memory") or {}
    inp = info.get("input") or {}
    touch = inp.get("touch") or {}
    total_kb = mem.get("total_kb")
    used_kb = mem.get("used_kb")
    w = fb.get("width")
    h = fb.get("height")
    rot = fb.get("rotate", 0)
    disp_w, disp_h = (h, w) if rot in (90, 270) else (w, h)
    return {
        "version": info.get("version"),
        "firmware": info.get("firmware"),
        "kernel": info.get("kernel"),
        "ip": info.get("ip"),
        "screen": {
            "width": disp_w,
            "height": disp_h,
            "bpp": fb.get("bpp"),
            "rotate": rot,
        }
        if fb
        else None,
        "battery": info.get("battery"),
        "cpu_percent": info.get("cpu_percent"),
        "memory_used_mb": round(used_kb / 1024.0, 1) if isinstance(used_kb, (int, float)) else None,
        "memory_total_mb": round(total_kb / 1024.0, 1) if isinstance(total_kb, (int, float)) else None,
        "running_apps": info.get("running_apps", []),
        "touch_detected": bool(touch),
        "touch_estimated": bool(touch.get("estimated_x") or touch.get("estimated_y")),
        "supported_keys": inp.get("supported_keys", []),
    }


def run_doctor(client: KscClient, cfg: dict[str, Any]) -> dict[str, Any]:
    warnings: list[str] = []
    checks: dict[str, Any] = {
        "config": {
            "url": cfg["url"],
            "token_set": bool(cfg["token"]),
            "token": redact_token(cfg["token"]),
            "default_log": cfg["default_log"],
            "preset": cfg["preset"],
            "config_source": cfg["config_source"],
        },
        "pillow_available": HAS_PIL,
    }
    if not HAS_PIL:
        warnings.append("Pillow not installed: --grid, --format webp/jpeg, and client resize unavailable")

    cfg_file = cfg.get("config_file")
    if cfg_file and cfg.get("token"):
        try:
            mode = os.stat(cfg_file).st_mode
            if mode & 0o077:
                warnings.append(
                    f"config file {cfg_file} has loose permissions ({oct(mode & 0o777)}); run chmod 600 {cfg_file}"
                )
        except OSError:
            pass

    try:
        h_code, health = client.health(timeout=5)
    except OSError as exc:
        return {
            "ok": False,
            "error": f"cannot reach daemon at {client.url}: {exc}",
            "checks": checks,
            "warnings": warnings,
        }

    checks["health"] = {"status": h_code, "response": health}
    if h_code != 200 or not health.get("ok"):
        return {
            "ok": False,
            "error": f"health check failed (HTTP {h_code})",
            "checks": checks,
            "warnings": warnings,
        }

    i_code, info = client.info(refresh=True, timeout=10)
    if i_code == 401:
        return {
            "ok": False,
            "error": "unauthorized (HTTP 401): set KSC_TOKEN or token in ~/.config/ksc/config.json",
            "checks": checks,
            "warnings": warnings,
        }
    if i_code != 200:
        return {
            "ok": False,
            "error": f"/api/info failed (HTTP {i_code}): {info.get('error', '')}",
            "checks": checks,
            "warnings": warnings,
        }

    summary = compact_info(info)
    checks["device"] = summary
    if not summary["screen"]:
        warnings.append("framebuffer unavailable")
    if not summary["touch_detected"]:
        warnings.append("no touchscreen device detected")
    elif summary["touch_estimated"]:
        warnings.append("touchscreen axis bounds are estimated; verify tap alignment with --grid")

    # Quick blank-screen check via low-res probe without polluting disk
    try:
        sc, sh, _ = client.request("/api/screen?scale=0.1", timeout=10)
        if sc == 200:
            white = _header(sh, "X-Screen-White") == "1"
            checks["screen_probe"] = {"ok": True, "white": white, "hash": _header(sh, "X-Frame-Hash")}
            if white:
                warnings.append("screen is completely white (possible Xorg crash; see scripts/recover-ui.sh)")
        else:
            checks["screen_probe"] = {"ok": False, "status": sc}
            warnings.append(f"screen capture probe failed (HTTP {sc})")
    except OSError as exc:
        checks["screen_probe"] = {"ok": False, "error": str(exc)}
        warnings.append(f"screen capture probe error: {exc}")

    return {"ok": True, "checks": checks, "warnings": warnings}


def _needs_client_settle(action_resp: dict[str, Any], settle_ms: int, wait_ms: int) -> bool:
    if settle_ms <= 0 or wait_ms <= 0:
        return False
    if "settled" in action_resp:
        return False
    return bool(action_resp.get("changed")) and bool(action_resp.get("hash"))


def _maybe_client_settle(
    client: KscClient,
    code: int,
    resp: dict[str, Any],
    settle_ms: int,
    wait_ms: int,
) -> None:
    if code != 200 or not _needs_client_settle(resp, settle_ms, wait_ms):
        return
    timeout_ms = max(settle_ms * 2, settle_ms + 1000)
    _, wresp = client.wait_settle(
        since=str(resp["hash"]),
        timeout_ms=timeout_ms,
        settle_ms=settle_ms,
    )
    resp["settled"] = True if not wresp.get("changed") else bool(wresp.get("settled"))
    resp["hash"] = str(wresp.get("hash") or resp["hash"])


def execute_step(
    client: KscClient,
    step: dict[str, Any],
    *,
    default_wait_ms: int = 3000,
    default_settle_ms: int = 500,
) -> dict[str, Any]:
    """Execute one structured action step against `kscd`."""
    kind = str(step.get("action") or step.get("type") or "").lower()
    wait_ms = int(step.get("wait_change_ms", step.get("wait", default_wait_ms)))
    settle_ms = int(step.get("settle_ms", step.get("settle", default_settle_ms)))

    if kind == "sleep":
        ms = int(step.get("ms", step.get("duration_ms", 300)))
        time.sleep(max(0, ms) / 1000.0)
        return {"ok": True, "action": "sleep", "ms": ms}

    if kind == "wait":
        since = str(step.get("since", ""))
        interval_ms = int(step.get("interval_ms", 100))
        code, resp = client.wait_settle(
            since=since,
            timeout_ms=wait_ms,
            settle_ms=settle_ms,
            interval_ms=interval_ms,
        )
        resp.setdefault("ok", code == 200)
        resp["action"] = "wait"
        resp["status"] = code
        return resp

    if kind in ("tap", "hold"):
        payload: dict[str, Any] = {
            "duration_ms": int(step.get("duration_ms", 55 if kind == "tap" else 800)),
            "wait_change_ms": wait_ms,
        }
        if settle_ms > 0 and wait_ms > 0:
            payload["settle_ms"] = settle_ms
        if "nx" in step and "ny" in step:
            payload["nx"] = float(step["nx"])
            payload["ny"] = float(step["ny"])
        elif "x" in step and "y" in step:
            if step.get("norm"):
                payload["nx"] = float(step["x"])
                payload["ny"] = float(step["y"])
            else:
                payload["x"] = float(step["x"])
                payload["y"] = float(step["y"])
        else:
            raise ValueError(f"{kind} requires x/y or nx/ny")

        code, resp = client.post_action(f"/api/{kind}", payload)
        _maybe_client_settle(client, code, resp, settle_ms, wait_ms)
        resp.setdefault("ok", code == 200)
        resp["action"] = kind
        resp["status"] = code
        return resp

    if kind == "swipe":
        payload = {
            "duration_ms": int(step.get("duration_ms", 250)),
            "steps": int(step.get("steps", 15)),
            "wait_change_ms": wait_ms,
        }
        if settle_ms > 0 and wait_ms > 0:
            payload["settle_ms"] = settle_ms
        if "direction" in step:
            payload["direction"] = str(step["direction"])
            payload["distance"] = float(step.get("distance", 0.6))
        elif all(k in step for k in ("nx1", "ny1", "nx2", "ny2")):
            for k in ("nx1", "ny1", "nx2", "ny2"):
                payload[k] = float(step[k])
        elif all(k in step for k in ("x1", "y1", "x2", "y2")):
            prefix = "n" if step.get("norm") else ""
            payload[f"{prefix}x1"] = float(step["x1"])
            payload[f"{prefix}y1"] = float(step["y1"])
            payload[f"{prefix}x2"] = float(step["x2"])
            payload[f"{prefix}y2"] = float(step["y2"])
        else:
            raise ValueError("swipe requires direction or x1/y1/x2/y2 or nx1/ny1/nx2/ny2")

        code, resp = client.post_action("/api/swipe", payload)
        _maybe_client_settle(client, code, resp, settle_ms, wait_ms)
        resp.setdefault("ok", code == 200)
        resp["action"] = "swipe"
        resp["status"] = code
        return resp

    if kind == "pinch":
        payload = {
            "start_dist": int(step.get("start_dist", 120)),
            "end_dist": int(step.get("end_dist", 420)),
            "duration_ms": int(step.get("duration_ms", 300)),
            "steps": int(step.get("steps", 15)),
        }
        if "x" in step or "y" in step:
            if "x" not in step or "y" not in step or "nx" in step or "ny" in step:
                raise ValueError("pinch expects one x/y or nx/ny coordinate pair")
            prefix = "n" if step.get("norm") else ""
            payload[f"{prefix}x"] = float(step["x"])
            payload[f"{prefix}y"] = float(step["y"])
        else:
            payload["nx"] = float(step.get("nx", 0.5))
            payload["ny"] = float(step.get("ny", 0.5))
    elif kind == "key":
        payload = {}
        key_val = step.get("key")
        code_val = step.get("code")
        if code_val is not None:
            payload["code"] = int(code_val)
        elif key_val is not None:
            if str(key_val).isdigit():
                payload["code"] = int(key_val)
            else:
                payload["key"] = str(key_val)
        else:
            raise ValueError("key step requires key or code")
        if step.get("hold_ms") is not None:
            payload["hold_ms"] = int(step["hold_ms"])

    if kind in ("pinch", "key"):
        # These endpoints only inject input, so measure changes around the POST.
        before_hash = ""
        if wait_ms > 0:
            baseline_code, w0 = client.wait_settle(timeout_ms=30, settle_ms=0)
            before_hash = str(w0.get("hash", ""))
            if baseline_code != 200 or not before_hash:
                return {
                    "action": kind, "ok": False, "status": baseline_code,
                    "error": w0.get("error", "no frame hash before input"),
                }

        code, resp = client.post_action(f"/api/{kind}", payload, timeout=30)
        if code == 200 and before_hash:
            try:
                wait_code, wresp = client.wait_settle(
                    since=before_hash, timeout_ms=wait_ms, settle_ms=settle_ms
                )
            except OSError as exc:
                resp["wait_error"] = str(exc)
            else:
                if wait_code != 200:
                    resp["wait_error"] = wresp.get("error", f"HTTP {wait_code}")
                else:
                    resp["changed"] = bool(wresp.get("changed"))
                    resp["settled"] = bool(wresp.get("settled"))
                    resp["hash"] = str(wresp.get("hash", ""))
                    resp["elapsed_ms"] = wresp.get("elapsed_ms")
        resp.setdefault("ok", code == 200)
        resp["action"] = kind
        resp["status"] = code
        return resp

    if kind == "repaint":
        payload = {
            "home": bool(step.get("home", False)),
            "flash": bool(step.get("flash", True)),
            "wait_change_ms": wait_ms,
        }
        if settle_ms > 0 and wait_ms > 0:
            payload["settle_ms"] = settle_ms
        code, resp = client.post_action(
            "/api/repaint", payload, timeout=80 if wait_ms else 30
        )
        _maybe_client_settle(client, code, resp, settle_ms, wait_ms)
        resp.setdefault("ok", code == 200)
        resp["action"] = "repaint"
        resp["status"] = code
        return resp

    raise ValueError(f"unsupported step action: {kind}")


def cleanup_shots(*, max_age_min: float = 60.0, remove_all: bool = False) -> dict[str, Any]:
    shot_dir = get_shot_dir()
    if not shot_dir.exists():
        return {"ok": True, "dir": str(shot_dir), "removed": 0, "remaining": 0}
    now = time.time()
    cutoff = now - max(0.0, max_age_min) * 60.0
    removed = 0
    remaining = 0
    # Only names generated by auto_shot_path are eligible, even with --all.
    shot_name = re.compile(r"[0-9]{8}-[0-9]{6}-[0-9]{3}-[A-Za-z0-9]{1,8}\.(?:png|jpg|webp)")
    for p in shot_dir.iterdir():
        if not shot_name.fullmatch(p.name) or p.is_symlink() or not p.is_file():
            continue
        if remove_all or p.stat().st_mtime <= cutoff:
            p.unlink(missing_ok=True)
            removed += 1
        else:
            remaining += 1
    return {"ok": True, "dir": str(shot_dir), "removed": removed, "remaining": remaining}

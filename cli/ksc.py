#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-only
# See NOTICE for the attribution requirement under GPLv3 section 7(b).
"""CLI client for KindleScreenControl (`kscd`) built for humans and AI agents."""

from __future__ import annotations

import argparse
import http.client
import json
from pathlib import Path
import sys
from typing import Any

# Ensure sibling `ksc_lib.py` is importable regardless of current working directory.
_CLI_DIR = str(Path(__file__).resolve().parent)
if _CLI_DIR not in sys.path:
    sys.path.insert(0, _CLI_DIR)

import ksc_lib  # noqa: E402


def _print_json(obj: Any) -> None:
    print(json.dumps(obj, ensure_ascii=False))


def _add_capture_flags(parser: argparse.ArgumentParser) -> None:
    parser.add_argument(
        "--preset",
        choices=("agent", "fast", "full"),
        default=None,
        help="Image preset: agent (<=800px 4-bit), fast (<=512px 4-bit), full (native)",
    )
    parser.add_argument("--scale", type=float, default=None, help="Explicit server scale factor (0.1..2.0)")
    parser.add_argument("--max-dim", type=int, default=None, help="Max width/height in pixels")
    parser.add_argument("--rotate", type=int, choices=(0, 90, 180, 270), help="Rotate capture clockwise in degrees")
    parser.add_argument("--crop", help="Pixel crop region x,y,w,h")
    parser.add_argument("--ncrop", help="Normalized crop region nx,ny,nw,nh (0..1)")
    parser.add_argument("--invert", action="store_true", help="Invert grayscale polarity")
    parser.add_argument("--grid", action="store_true", help="Overlay normalized 0..1 coordinate grid")
    parser.add_argument("--grid-step", type=float, default=0.1, help="Grid spacing in normalized units (default: 0.1)")
    parser.add_argument("--format", dest="fmt", choices=("png", "webp", "jpeg"), default=None, help="Output image format")
    parser.add_argument("--quantize", type=int, default=None, help="Grayscale levels (e.g. 16 for 4-bit E-Ink, 0=off)")


def _build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(description="Control and debug a Kindle running kscd")
    parser.add_argument(
        "--url",
        default=None,
        help="Base URL of kscd (default: $KSC_URL, ~/.config/ksc/config.json, or http://127.0.0.1:6789)",
    )
    parser.add_argument(
        "--token",
        default=None,
        help="Optional Bearer auth token ($KSC_TOKEN or ~/.config/ksc/config.json)",
    )
    sub = parser.add_subparsers(dest="cmd", required=True)

    sub.add_parser("health", help="Check daemon health")
    sub.add_parser("inspect", help="List Kindle X11 windows and bounds as JSON without capturing pixels")

    p_info = sub.add_parser("info", help="Print device metadata, framebuffer, touch, battery, and running apps")
    p_info.add_argument("--compact", action="store_true", help="Output concise agent-friendly JSON summary")

    sub.add_parser("doctor", help="Diagnose daemon reachability, auth, framebuffer, touch, and local tools")

    p_cfg = sub.add_parser("config", help="Inspect or update resolved CLI configuration")
    p_cfg.add_argument("action", nargs="?", default="show", choices=("show", "set"))
    p_cfg.add_argument("--url", dest="cfg_url", default=None, help="Set default kscd URL (for 'config set')")
    p_cfg.add_argument("--token", dest="cfg_token", default=None, help="Set Bearer token (prefer --token-stdin)")
    p_cfg.add_argument("--token-stdin", action="store_true", help="Read Bearer token from stdin (for 'config set')")
    p_cfg.add_argument("--clear-token", action="store_true", help="Remove stored token (for 'config set')")
    p_cfg.add_argument("--default-log", dest="cfg_default_log", default=None, help="Set default log path (for 'config set')")
    p_cfg.add_argument("--preset", dest="cfg_preset", choices=("agent", "fast", "full"), default=None, help="Set default image preset (for 'config set')")

    p_clean = sub.add_parser("cleanup", help="Remove auto-named screenshots from KSC_SHOT_DIR (default /tmp/ksc-shots)")
    p_clean.add_argument("--max-age-min", type=float, default=60.0, help="Remove files older than N minutes")
    p_clean.add_argument("--all", action="store_true", help="Remove all temporary screenshots")

    p_shot = sub.add_parser("shot", help="Capture screen PNG (legacy-compatible)")
    p_shot.add_argument("output", nargs="?", default="kindle-shot.png", help="Output image path")
    _add_capture_flags(p_shot)

    p_snap = sub.add_parser("snap", help="Agent-friendly screenshot saved under /tmp/ksc-shots by default")
    p_snap.add_argument("output", nargs="?", default=None, help="Optional output path (auto-generated if omitted)")
    _add_capture_flags(p_snap)

    p_wait = sub.add_parser("wait", help="Wait until the framebuffer changes (and optionally settles)")
    p_wait.add_argument("--since", default="", help="Previous frame hash")
    p_wait.add_argument("--timeout", type=int, default=5000, help="Timeout in ms")
    p_wait.add_argument("--settle", type=int, default=0, help="Wait until screen stays stable for N ms after change")
    p_wait.add_argument("--interval", type=int, default=100, help="Poll interval in ms")

    p_tap = sub.add_parser("tap", help="Tap at pixel (x, y) or normalized (0..1) coordinates")
    p_tap.add_argument("x", type=float)
    p_tap.add_argument("y", type=float)
    p_tap.add_argument("--norm", action="store_true", help="Treat coordinates as normalized 0..1")
    p_tap.add_argument("--duration", type=int, default=55, help="Touch hold duration in ms")
    p_tap.add_argument("--wait", type=int, default=0, help="Wait up to N ms for screen change")
    p_tap.add_argument("--settle", type=int, default=0, help="Wait until screen settles for N ms after change")

    p_hold = sub.add_parser("hold", help="Long-press at pixel or normalized coordinates")
    p_hold.add_argument("x", type=float)
    p_hold.add_argument("y", type=float)
    p_hold.add_argument("--norm", action="store_true", help="Treat coordinates as normalized 0..1")
    p_hold.add_argument("--duration", type=int, default=800, help="Hold duration in ms")
    p_hold.add_argument("--wait", type=int, default=0, help="Wait up to N ms for screen change")
    p_hold.add_argument("--settle", type=int, default=0, help="Wait until screen settles for N ms after change")

    p_swipe = sub.add_parser("swipe", help="Swipe by coordinates or direction")
    p_swipe.add_argument("args", nargs="+", help="Either <left|right|up|down> OR <x1 y1 x2 y2>")
    p_swipe.add_argument("--norm", action="store_true", help="Treat coordinates as normalized 0..1")
    p_swipe.add_argument("--distance", type=float, default=0.6, help="Normalized distance for directional swipe")
    p_swipe.add_argument("--duration", type=int, default=250, help="Swipe duration in ms")
    p_swipe.add_argument("--steps", type=int, default=15, help="Number of intermediate move steps")
    p_swipe.add_argument("--wait", type=int, default=0, help="Wait up to N ms for screen change")
    p_swipe.add_argument("--settle", type=int, default=0, help="Wait until screen settles for N ms after change")

    p_pinch = sub.add_parser("pinch", help="Two-finger pinch/zoom gesture")
    p_pinch.add_argument("--nx", type=float, default=0.5)
    p_pinch.add_argument("--ny", type=float, default=0.5)
    p_pinch.add_argument("--start-dist", type=int, default=120)
    p_pinch.add_argument("--end-dist", type=int, default=420)
    p_pinch.add_argument("--duration", type=int, default=300)

    p_key = sub.add_parser("key", help="Send a hardware key event")
    p_key.add_argument("key", help="Key name (power, home, back, up, down, left, right, pageup, pagedown, enter) or numeric code")
    p_key.add_argument("--hold", type=int, help="Explicit evdev hold duration in ms")

    p_repaint = sub.add_parser("repaint", help="Ask kscd to repaint the Kindle UI/display safely")
    p_repaint.add_argument("--home", action="store_true", help="Re-enable pillow and focus Kindle Home booklet")
    p_repaint.add_argument("--no-flash", action="store_true", help="Skip eips full E-Ink refresh flash")
    p_repaint.add_argument("--wait", type=int, default=0, help="Wait up to N ms for screen change")
    p_repaint.add_argument("--settle", type=int, default=0, help="Wait until screen settles for N ms after change")

    p_logs = sub.add_parser("logs", help="Tail a safe log file or dmesg on the Kindle")
    p_logs.add_argument("path", nargs="?", default=None)
    p_logs.add_argument("--lines", type=int, default=80)
    p_logs.add_argument("--grep", default="")
    p_logs.add_argument("--since-bytes", type=int, default=None, help="Read only bytes appended after this offset")
    p_logs.add_argument("--json", action="store_true", help="Output raw JSON metadata including byte size")
    p_logs.add_argument("--save-cursor", default=None, help="Save current log position under NAME")
    p_logs.add_argument("--since-cursor", default=None, help="Read only lines appended since saved cursor NAME")

    p_act = sub.add_parser("act", help="Single-turn loop: action -> settle -> screenshot + log delta")
    p_act.add_argument("action", choices=("tap", "hold", "swipe", "key", "wait"))
    p_act.add_argument("args", nargs="*", help="Arguments for the action (e.g. '0.5 0.5', 'left', 'home')")
    p_act.add_argument("--norm", action="store_true", help="Treat coordinates as normalized 0..1")
    p_act.add_argument("--distance", type=float, default=0.6)
    p_act.add_argument("--duration", type=int, default=None)
    p_act.add_argument("--steps", type=int, default=15)
    p_act.add_argument("--hold", type=int, default=None, help="Key hold duration in ms")
    p_act.add_argument("--wait", type=int, default=3000, help="Wait up to N ms for screen change (default: 3000)")
    p_act.add_argument("--settle", type=int, default=500, help="Wait until screen settles for N ms (default: 500)")
    p_act.add_argument("--no-shot", action="store_true", help="Skip post-action screenshot")
    p_act.add_argument("--out", default=None, help="Output path for post-action screenshot")
    p_act.add_argument("--log", default=None, help="Log path to delta before/after action (or $KSC_LOG)")
    p_act.add_argument("--log-grep", default="", help="Substring filter for returned log delta")
    p_act.add_argument("--log-max", type=int, default=40, help="Max new log lines to return (default: 40)")
    _add_capture_flags(p_act)

    p_run = sub.add_parser("run", help="Execute a JSON sequence of steps in one command")
    p_run.add_argument("source", nargs="?", default=None, help="Path to JSON file or '-' for stdin")
    p_run.add_argument("--steps", default=None, help="Inline JSON array of step objects")
    p_run.add_argument("--wait", type=int, default=3000, help="Default wait_change_ms per step")
    p_run.add_argument("--settle", type=int, default=500, help="Default settle_ms per step")
    p_run.add_argument("--shot-each", action="store_true", help="Capture a screenshot after every step")
    p_run.add_argument("--no-shot", action="store_true", help="Skip final screenshot")
    p_run.add_argument("--stop-on-no-change", action="store_true", help="Abort sequence if a waited step cannot confirm a screen change")
    p_run.add_argument("--log", default=None, help="Log path to delta across the whole sequence")
    p_run.add_argument("--log-grep", default="")
    p_run.add_argument("--log-max", type=int, default=60)
    _add_capture_flags(p_run)

    return parser


def _build_act_step(ns: argparse.Namespace) -> dict[str, Any]:
    action = ns.action
    step: dict[str, Any] = {
        "action": action,
        "wait_change_ms": ns.wait,
        "settle_ms": ns.settle,
    }
    if action in ("tap", "hold"):
        if len(ns.args) != 2:
            raise ValueError(f"act {action} expects <x> <y>")
        step["x"] = float(ns.args[0])
        step["y"] = float(ns.args[1])
        step["norm"] = bool(ns.norm)
        if ns.duration is not None:
            step["duration_ms"] = ns.duration
    elif action == "swipe":
        step["steps"] = ns.steps
        if ns.duration is not None:
            step["duration_ms"] = ns.duration
        if len(ns.args) == 1:
            step["direction"] = ns.args[0]
            step["distance"] = ns.distance
        elif len(ns.args) == 4:
            x1, y1, x2, y2 = (float(v) for v in ns.args)
            step.update({"x1": x1, "y1": y1, "x2": x2, "y2": y2, "norm": bool(ns.norm)})
        else:
            raise ValueError("act swipe expects <direction> or <x1 y1 x2 y2>")
    elif action == "key":
        if len(ns.args) != 1:
            raise ValueError("act key expects <name|code>")
        step["key"] = ns.args[0]
        if ns.hold is not None:
            step["hold_ms"] = ns.hold
    elif action == "wait":
        if ns.args:
            step["since"] = ns.args[0]
    return step


def _capture_kwargs(
    ns: argparse.Namespace,
    cfg: dict[str, Any],
    output: str | None = None,
    *,
    use_default_preset: bool = True,
) -> dict[str, Any]:
    return {
        "output": output,
        "preset": ns.preset or cfg["preset"] if use_default_preset else ns.preset,
        "scale": ns.scale,
        "max_dim": ns.max_dim,
        "rotate": ns.rotate,
        "crop": ns.crop,
        "ncrop": ns.ncrop,
        "invert": ns.invert,
        "grid": ns.grid,
        "grid_step": ns.grid_step,
        "fmt": ns.fmt,
        "quantize": ns.quantize,
    }


def main() -> None:
    parser = _build_parser()
    ns = parser.parse_args()
    cfg = ksc_lib.load_config(cli_url=ns.url, cli_token=ns.token)
    client = ksc_lib.KscClient(cfg["url"], token=cfg["token"])

    if ns.cmd == "config":
        if ns.action == "set":
            new_url = ns.cfg_url if ns.cfg_url is not None else ns.url
            new_token = ns.cfg_token if ns.cfg_token is not None else ns.token
            if ns.token_stdin:
                new_token = sys.stdin.read().rstrip("\r\n")
            saved = ksc_lib.save_config(
                url=new_url,
                token=new_token,
                clear_token=ns.clear_token,
                default_log=ns.cfg_default_log,
                preset=ns.cfg_preset,
            )
            _print_json(saved)
            return
        safe = dict(cfg)
        safe["token"] = ksc_lib.redact_token(safe["token"])
        safe["token_set"] = bool(cfg["token"])
        _print_json(safe)
        return

    if ns.cmd == "cleanup":
        _print_json(ksc_lib.cleanup_shots(max_age_min=ns.max_age_min, remove_all=ns.all))
        return

    if ns.cmd == "doctor":
        report = ksc_lib.run_doctor(client, cfg)
        _print_json(report)
        sys.exit(0 if report["ok"] else 1)

    if ns.cmd == "health":
        code, _, data = client.request("/api/health")
        print(data.decode("utf-8", errors="replace"))
        sys.exit(0 if code == 200 else 1)

    if ns.cmd == "inspect":
        code, report = client.inspect()
        _print_json(report)
        sys.exit(0 if code == 200 and report.get("ok") else 1)

    if ns.cmd == "info":
        code, info = client.info(refresh=True)
        if code != 200:
            sys.exit(json.dumps(info))
        out = ksc_lib.compact_info(info) if ns.compact else info
        print(json.dumps(out, indent=2))
        sys.exit(0)

    if ns.cmd == "shot":
        try:
            res = client.capture(
                **_capture_kwargs(ns, cfg, output=ns.output, use_default_preset=False)
            )
        except (RuntimeError, ValueError) as exc:
            print(str(exc), file=sys.stderr)
            sys.exit(1)
        out = {
            "ok": True,
            "path": res["path"],
            "bytes": res["bytes"],
            "hash": res["hash"],
            "width": str(res["width"]),
            "height": str(res["height"]),
        }
        if ns.preset or ns.grid or ns.fmt or ns.max_dim or ns.ncrop or ns.quantize:
            out.update(
                {
                    "screen_width": res["screen_width"],
                    "screen_height": res["screen_height"],
                    "image_width": res["width"],
                    "image_height": res["height"],
                    "scale": res["scale"],
                    "grid": res["grid"],
                    "format": res["format"],
                }
            )
        _print_json(out)
        return

    if ns.cmd == "snap":
        res = client.capture(**_capture_kwargs(ns, cfg, output=ns.output))
        _print_json(res)
        return

    if ns.cmd == "wait":
        code, resp = client.wait_settle(
            since=ns.since,
            timeout_ms=ns.timeout,
            settle_ms=ns.settle,
            interval_ms=ns.interval,
        )
        _print_json(resp)
        sys.exit(0 if code == 200 else 1)

    if ns.cmd in ("tap", "hold"):
        payload: dict[str, Any] = {"duration_ms": ns.duration, "wait_change_ms": ns.wait}
        if ns.settle > 0 and ns.wait > 0:
            payload["settle_ms"] = ns.settle
        if ns.norm:
            payload["nx"] = ns.x
            payload["ny"] = ns.y
        else:
            payload["x"] = ns.x
            payload["y"] = ns.y
        code, resp = client.post_action(
            f"/api/{ns.cmd}", payload, timeout=80 if payload.get("wait_change_ms") else 30
        )
        _print_json(resp)
        sys.exit(0 if code == 200 else 1)

    if ns.cmd == "swipe":
        payload = {"duration_ms": ns.duration, "steps": ns.steps, "wait_change_ms": ns.wait}
        if ns.settle > 0 and ns.wait > 0:
            payload["settle_ms"] = ns.settle
        if len(ns.args) == 1:
            payload["direction"] = ns.args[0]
            payload["distance"] = ns.distance
        elif len(ns.args) == 4:
            x1, y1, x2, y2 = (float(v) for v in ns.args)
            if ns.norm:
                payload.update({"nx1": x1, "ny1": y1, "nx2": x2, "ny2": y2})
            else:
                payload.update({"x1": x1, "y1": y1, "x2": x2, "y2": y2})
        else:
            parser.error("swipe expects <direction> or <x1 y1 x2 y2>")
        code, resp = client.post_action(
            "/api/swipe", payload, timeout=80 if payload.get("wait_change_ms") else 30
        )
        _print_json(resp)
        sys.exit(0 if code == 200 else 1)

    if ns.cmd == "pinch":
        payload = {
            "nx": ns.nx,
            "ny": ns.ny,
            "start_dist": ns.start_dist,
            "end_dist": ns.end_dist,
            "duration_ms": ns.duration,
        }
        code, resp = client.post_action("/api/pinch", payload, timeout=30)
        _print_json(resp)
        sys.exit(0 if code == 200 else 1)

    if ns.cmd == "key":
        payload = {} if ns.hold is None else {"hold_ms": ns.hold}
        if ns.key.isdigit():
            payload["code"] = int(ns.key)
        else:
            payload["key"] = ns.key
        code, resp = client.post_action("/api/key", payload, timeout=30)
        _print_json(resp)
        sys.exit(0 if code == 200 else 1)

    if ns.cmd == "repaint":
        payload = {
            "home": bool(ns.home),
            "flash": not bool(ns.no_flash),
            "wait_change_ms": ns.wait,
        }
        if ns.settle > 0 and ns.wait > 0:
            payload["settle_ms"] = ns.settle
        code, resp = client.post_action(
            "/api/repaint", payload, timeout=80 if payload.get("wait_change_ms") else 30
        )
        _print_json(resp)
        sys.exit(0 if code == 200 else 1)

    if ns.cmd == "logs":
        default_log = cfg["default_log"] or "/mnt/us/sakurareader/sakura.log"
        if ns.save_cursor:
            log_path = ns.path or default_log
            cursor = client.snapshot_log(log_path)
            if not cursor or cursor.get("mode") == "error":
                print(json.dumps(cursor), file=sys.stderr)
                sys.exit(1)
            saved_path = ksc_lib.save_named_cursor(ns.save_cursor, cursor)
            _print_json({"ok": True, "cursor": ns.save_cursor, "file": str(saved_path), **cursor})
            return

        if ns.since_cursor:
            cursor = ksc_lib.load_named_cursor(ns.since_cursor)
            log_path = ns.path or str(cursor.get("path") or default_log)
            delta = client.read_log_delta(
                log_path, cursor, max_lines=ns.lines, grep=ns.grep
            )
            if ns.json:
                _print_json(delta)
            else:
                for line in delta.get("lines", []):
                    print(line)
            sys.exit(0 if delta.get("ok") else 1)

        log_path = ns.path or default_log
        code, obj = client.logs(
            log_path, lines=ns.lines, grep=ns.grep, since_bytes=ns.since_bytes
        )
        if code != 200:
            print(json.dumps(obj), file=sys.stderr)
            sys.exit(1)
        if ns.json:
            _print_json(obj)
        else:
            for line in obj.get("lines", []):
                print(line)
        return

    if ns.cmd == "act":
        log_path = ns.log if ns.log is not None else cfg["default_log"]
        cursor = client.snapshot_log(log_path) if log_path else None
        step = _build_act_step(ns)
        result = ksc_lib.execute_step(
            client, step, default_wait_ms=ns.wait, default_settle_ms=ns.settle
        )
        if not ns.no_shot and result.get("ok"):
            try:
                result["shot"] = client.capture(**_capture_kwargs(ns, cfg, output=ns.out))
            except (RuntimeError, ValueError) as exc:
                result["shot_error"] = str(exc)
        if log_path:
            result["logs"] = client.read_log_delta(
                log_path, cursor, max_lines=ns.log_max, grep=ns.log_grep
            )
        _print_json(result)
        sys.exit(0 if result.get("ok") else 1)

    if ns.cmd == "run":
        if ns.steps is not None:
            raw_steps = ns.steps
        elif ns.source == "-" or ns.source is None:
            raw_steps = sys.stdin.read()
        else:
            raw_steps = Path(ns.source).read_text(encoding="utf-8")
        steps = json.loads(raw_steps)
        if not isinstance(steps, list):
            raise ValueError("steps must be a JSON array")

        log_path = ns.log if ns.log is not None else cfg["default_log"]
        cursor = client.snapshot_log(log_path) if log_path else None
        results: list[dict[str, Any]] = []
        ok = True
        cap_kw = _capture_kwargs(ns, cfg, output=None)
        for idx, step in enumerate(steps):
            if not isinstance(step, dict):
                raise ValueError(f"step {idx} must be a JSON object")
            if str(step.get("action") or step.get("type") or "").lower() == "snap":
                s_kw = dict(cap_kw)
                if "out" in step:
                    s_kw["output"] = step["out"]
                if "grid" in step:
                    s_kw["grid"] = bool(step["grid"])
                if "ncrop" in step:
                    s_kw["ncrop"] = step["ncrop"]
                if "preset" in step:
                    s_kw["preset"] = step["preset"]
                res: dict[str, Any] = {"action": "snap", "shot": client.capture(**s_kw), "ok": True}
            else:
                res = ksc_lib.execute_step(
                    client, step, default_wait_ms=ns.wait, default_settle_ms=ns.settle
                )
                if ns.shot_each and res.get("ok") and not ns.no_shot:
                    res["shot"] = client.capture(**cap_kw)
            results.append({"index": idx, **res})
            if not res.get("ok"):
                ok = False
                break
            if ns.stop_on_no_change and (res.get("changed") is False or res.get("wait_error")):
                ok = False
                break

        out: dict[str, Any] = {"ok": ok, "steps": results}
        if not ns.no_shot and not ns.shot_each and (not results or results[-1].get("action") != "snap"):
            try:
                out["final_shot"] = client.capture(**cap_kw)
            except (RuntimeError, ValueError) as exc:
                out["shot_error"] = str(exc)
        if log_path:
            out["logs"] = client.read_log_delta(
                log_path, cursor, max_lines=ns.log_max, grep=ns.log_grep
            )
        _print_json(out)
        sys.exit(0 if ok else 1)


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError, RuntimeError, http.client.HTTPException) as exc:
        sys.exit(f"ksc: {exc}")

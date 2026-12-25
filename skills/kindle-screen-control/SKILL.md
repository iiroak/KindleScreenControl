---
name: kindle-screen-control
description: "Debug, inspect, screenshot, tap, swipe, press keys, and read log deltas on a Kindle running KindleScreenControl (`kscd`) using the `ksc` CLI."
---

# KindleScreenControl (`ksc`) Agent Playbook

Use `ksc` (HTTP client to `kscd`, no SSH needed for UI/logs) whenever you need to observe, interact with, or debug a Kindle screen or E-Ink app (SakuraReader, KOReader, KPPMainApp, etc.).

## 1. Check connectivity first

For text-only inspection of the Amazon UI, start with `ksc inspect` alone. It requests only `/api/inspect`. Skip `doctor` in this mode because its white-screen probe fetches an image. After an intended action, use `ksc act … --no-shot` followed by `ksc inspect`.

Read `windows` front to back. Each `box` is `[x, y, width, height]` in X11 pixels. A `partial` window may be clipped or covered. These are approximate window bounds, so never infer a button or safe tap from the center. Names such as `pillowAlert` and `searchBar` can identify dialogs and navigation regions. Inner labels and direct framebuffer apps are unavailable. The X11 state can be stale under SakuraReader or KOReader. Report limitations on older daemons (404) or missing X11 (503). Do not fetch a screenshot when the user requested text only.

For general diagnostics with a screen probe, run

```bash
ksc doctor
```

Returns JSON with daemon reachability, auth status, firmware, rotated screen size, battery, CPU/RAM, running apps, `touch_detected`, `touch_estimated`, `supported_keys`, blank-white screen probe, and Pillow availability.

Configuration priority: CLI flags (`--url`, `--token`) > env (`KSC_URL`, `KSC_TOKEN`, `KSC_LOG`, `KSC_PRESET`) > `~/.config/ksc/config.json` (keys: `url`, `token`, `default_log`, `preset`, mode `600`) > defaults. Save config securely (writes mode `600` automatically) with `printf '%s' "$TOKEN" | ksc config set --url http://<kindle-ip>:6789 --token-stdin`, and inspect with `ksc config show` (token is redacted).

## 2. Golden debug loop (minimum turns, minimum tokens)

1. **See where you are with a normalized coordinate grid**:
   ```bash
   ksc snap --grid
   ```
   Saves under `/tmp/ksc-shots/` (never pollutes the repo) and prints JSON with `path`, `width`, `height`, `hash`, `white`, `bytes`. Open `path` with your file/image reader. Grid lines are labeled in global normalized `0.0–1.0` coordinates matching `--norm` (including when combined with `--ncrop` or `--crop`).

2. **Act + wait for E-Ink settle + screenshot + log delta in ONE command**:
   ```bash
   ksc act tap 0.50 0.85 --norm --grid --log /mnt/us/sakurareader/sakura.log --log-grep error
   ```
   Works for `tap`, `hold`, `swipe`, `key`, and `wait`. Default `--wait 3000 --settle 500` waits for the first pixel change and then for the E-Ink screen to stay stable for 500 ms before capturing.
   Read the returned `shot.path` and inspect `logs.lines` (only lines appended *after* the action started).

3. **Clean up temporary screenshots when done**. Use a dedicated `KSC_SHOT_DIR` for concurrent sessions. This removes all automatically named captures in that directory.
   ```bash
   ksc cleanup --all
   ```

## 3. Token & bandwidth optimization

| Preset / Flag | Behavior | When to use |
| --- | --- | --- |
| `--preset fast` | ≤512px, 4-bit E-Ink grayscale PNG | Quick state checks (home vs reader vs dialog) |
| `--preset agent` (default) | ≤800px, 4-bit E-Ink grayscale PNG | Normal navigation, reading menus, tapping buttons |
| `--ncrop nx,ny,nw,nh` | Server-side crop at native resolution | Zooming into small text, icons, or dialogs cheaply |
| `--preset full` | Full native PNG, untouched | Pixel-level typography/rendering inspection |
| `--format webp` | Lossy WebP (q=82) | Even smaller files when fine sharpness isn't critical |
| `--no-shot` | Skip screenshot in `act`/`run` | Blind navigation or when you only care about logs |

Example close-up of a bottom menu without spending tokens on the whole page:
```bash
ksc snap --ncrop 0.0,0.75,1.0,0.25 --preset full
```

## 4. Multi-step sequences (`ksc run`)

Batch known navigation steps into a single call instead of multiple turns:

```bash
ksc run --steps '[
  {"action": "tap", "nx": 0.5, "ny": 0.5},
  {"action": "swipe", "direction": "left", "wait_change_ms": 2000, "settle_ms": 500}
]' --log /mnt/us/sakurareader/sakura.log --stop-on-no-change
```

Supported step actions: `tap`, `hold`, `swipe`, `pinch`, `key`, `repaint`, `wait`, `sleep`, `snap`. Add `--shot-each` to inspect every step, or keep the default final screenshot only.

Each gesture already waits for a change and a stable frame by default. A separate `wait` without `since` expects another change. With `--stop-on-no-change`, the sequence stops if the screen stays unchanged or a read fails after input. Check `wait_error` before deciding what to do next. Never replay a gesture automatically.

## 5. Log cursors across SSH deploys or scripts

```bash
ksc logs /mnt/us/sakurareader/sakura.log --save-cursor before-deploy
# ... deploy / restart app over SSH ...
ksc logs /mnt/us/sakurareader/sakura.log --since-cursor before-deploy --lines 100
```

Uses server-side byte-offset cursors (`since_bytes`) on current `kscd` (with `truncated: true` detection on log rotation) and falls back automatically to client-side suffix diffing on older `kscd` or `dmesg`. Allowed log roots: `/mnt/us/`, `/var/log/`, `/tmp/`, or `dmesg`.

## 6. Common failure modes

- **Leftover framebuffer artifacts after direct `/dev/fb0` drawing**: run `ksc repaint --home --wait 2000 --settle 500` (requires `kscd` with `POST /api/repaint`; skips missing tools safely and never restarts services or reboots).
- **All-white screen (`white: true`)**: often an Xorg crash after exiting a custom reader. Check `/var/log/Xorg.0.log.old` via `ksc logs /var/log/Xorg.0.log.old --lines 80` before running `scripts/recover-ui.sh` over SSH.
- **HTTP 401 Unauthorized**: set `KSC_TOKEN` or `~/.config/ksc/config.json` (never print or commit tokens).
- **HTTP 409 input busy**: a previous gesture is still running. Do not replay gestures blindly.
- **Estimated touch bounds (`touch_estimated: true`)**: verify tap alignment with `ksc snap --grid` before automating taps.
- **Power key disconnects Wi-Fi**: consult `supported_keys` in `ksc doctor` before sending hardware keys; avoid short `power` presses unless intended.
- **Older `kscd` without `settle_ms` or `since_bytes`**: `ksc` detects missing fields and falls back client-side automatically.

## Release versions

Use the calendar date in America/Santiago. The first tag is `vYYYY.M.D`. Repeat releases on that date use `vYYYY.M.D-1`, `-2`, and so on. Never increment the day to create a new release, including update tests. In the source repository run `./scripts/release-version.py --next`, follow the release instructions in CONTRIBUTING.md and run `./scripts/release-version.py --check` before publishing. Compare revisions numerically. A suffix is a stable daily revision.

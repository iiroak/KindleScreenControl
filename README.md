# KindleScreenControl

Open-source screen capture, Linux `evdev` input injection, and debugging daemon (`kscd`) built for **modern Kindles (including Kindle Paperwhite 12 / FW 5.20.x)** and **custom E-Ink apps** (SakuraReader, KOReader, etc.) that stop the stock X11 UI.

![KindleScreenControl web interface showing the Kindle library, gesture controls and device statistics](docs/images/kindle-screen-control.png)

[Español](README.es.md) · [Download](#quick-start) · [Contributing](CONTRIBUTING.md) · [Security](SECURITY.md)

The compatibility target starts at **10th generation** (Kindle, Paperwhite 4 and Oasis 3) through 2026 releases. 13 official Amazon firmwares were unpacked and inspected (ABI, kernels, display, input `.ko` modules, `udev`, `upstart`, `powerd`, `iptables`, `dmesg`). Only the Paperwhite 12 has [prior hardware results](docs/PW12.md). See the [model matrix](COMPATIBILITY.md) and the [tester guide](TESTING.md) (use `kscd --diag` or `scripts/kindle/diag.sh` to produce a sanitized `/mnt/us/ksc-diag.txt` report).

## Why not the original `screenControl`?

| Feature | Legacy `screenControlHF` | KindleScreenControl (`kscd`) |
| --- | --- | --- |
| Source code | Closed-source leaked Amazon Lab126 binary | Open-source GPL-3.0-only (Rust + Python CLI + Web UI) |
| Dependencies | `liblipc`, `libframebuffer_utils`, `libkiwiproxy`, `libXtst`, `libsoup`, `libcjson` | Static `armv7-unknown-linux-musleabihf` binary with embedded web assets |
| Works when X11 is stopped (KOReader / SakuraReader) | No — relies on X11 `XTestFakeMotionEvent` | Yes — injects straight into Linux `/dev/input/eventX` |
| Framebuffer capture | Proprietary `libframebuffer_utils` | Direct `/dev/fb0` (`8/16/24/32 bpp`, `yoffset`, rotation, crop, scale) |
| Automation & AI Agent API | Ad-hoc `/screen?x=&y=` | REST + JSON + SSE (`/api/health`, `/api/info`, `/api/screen`, `/api/screen/wait`, `/api/tap`, `/api/hold`, `/api/swipe`, `/api/pinch`, `/api/key`, `/api/repaint`, `/api/logs`, `/api/events`) |
| Wait for framebuffer change | No | Yes (`wait_change_ms` & `/api/screen/wait`) |
| Log tailing | No | Yes (`GET /api/logs`, safe paths + `dmesg`) |

### Important Kindle 12 (`armv7l`, kernel 5.15) note

On 32-bit ARM Linux, the kernel expects a **16-byte** `struct input_event` (32-bit `tv_sec`/`tv_usec`). Standard `libc::input_event` on musl 1.2+ is 24 bytes (64-bit `time_t`), which corrupts/misaligns multi-event `write()` calls to `/dev/input/event1`. `kscd` explicitly defines a 16-byte `#[repr(C)] RawInputEvent` on 32-bit targets.

## Quick Start

You need a **jailbroken Kindle** with an external launcher or SSH. Use a trusted network. By default anyone who can reach port 6789 can control the reader. [Configure access](#security) before starting the server.

**v2026.12.26-2** uses the local date in Santiago. Same-day revisions append a hyphen and an increasing number. The same static ARMv7 hard-float binaries target generations 11 and 12. Earlier hardware tests cover the Paperwhite 12 only. This release and its KPM hooks still need on-device testing.

Choose one installation method. All three share the same files. Back up `config.toml` before switching methods. Verify downloads with [SHA256SUMS](https://github.com/iiroak/KindleScreenControl/releases/download/v2026.12.26-2/SHA256SUMS).

### USB

Download [KindleScreenControl-v2026.12.26-2-kindle.zip](https://github.com/iiroak/KindleScreenControl/releases/download/v2026.12.26-2/KindleScreenControl-v2026.12.26-2-kindle.zip) and extract it directly to the root of the Kindle drive (`/mnt/us/`). Your launcher must support Library scripts. Check for these paths before ejecting the drive.

- `/mnt/us/documents/KindleScreenControl.sh` — appears as a book titled **Kindle Screen Control** in your Library.
- `/mnt/us/kindle-screen-control/` — contains `ksc-ui`, `kscd`, and helper scripts.

Safely eject the Kindle and tap **Kindle Screen Control** in your Library. On first launch it automatically enables execute permissions on `bin/*` (no SSH needed).

### KPM

With [KPM](https://github.com/KindleModding/KPM) installed, copy [kindle-screen-control_2026.12.26-2_kindlehf.kpkg](https://github.com/iiroak/KindleScreenControl/releases/download/v2026.12.26-2/kindle-screen-control_2026.12.26-2_kindlehf.kpkg) to the root of the Kindle drive **without extracting it**. Eject the drive and run these commands in a Kindle shell.

```sh
/var/local/kmc/bin/kpm install file:///mnt/us/kindle-screen-control_2026.12.26-2_kindlehf.kpkg
/var/local/kmc/bin/kpm launch kindle-screen-control
```

The Library shortcut runs the same launch command. KPM upgrades preserve `config.toml`. To remove the app and configuration, run `/var/local/kmc/bin/kpm uninstall kindle-screen-control`.

### SSH

Build the binaries as described below or extract the two executables from the ZIP's `kindle-screen-control/bin/` into `dist/` in your checkout.

Verify the SSH host key before deploying. For upgrades, stop the managed instance first. If upgrading from 0.1.0, its old stop script calls `killall`. Use the current local stop script to target only the managed PID.

```bash
ssh root@<kindle-ip> sh < scripts/kindle/stop.sh
./scripts/deploy-kindle.sh <kindle-ip>
```

The deploy script accepts an SSH identity or a password supplied via `KINDLE_PASS`. It installs `/mnt/us/kindle-screen-control/` and `/mnt/us/documents/KindleScreenControl.sh` while preserving `config.toml`. You can also start the daemon headlessly via SSH:

```bash
ssh root@<kindle-ip> '/mnt/us/kindle-screen-control/bin/start.sh'
```

### Build from source

Run on Linux with Docker, Bash, Python 3, `file` and `sha256sum`.

```bash
./scripts/build-arm.sh
./scripts/package-release.sh
```

The outputs in `dist/` include `kscd`, `ksc-ui`, the USB ZIP, a KPM v2 package and `SHA256SUMS`. Packaging works offline. For the [official packaging workflow](https://kindlemodding.org/kindle-dev/kpm/creating-a-package.html), set `KPM_HELPER` to the path of [kpm-helper.py](https://github.com/KindleModding/KPM/blob/4800e09412ceee6cc85ca924dc13fb27ba867d9b/kpm-helper.py) with Python 3.12 or newer before running the second script.

## Updating from the Kindle

If an older release cannot read hyphenated versions, or a USB/SSH installation of `2026.12.25-1` or `2026.12.25-2` shows “Update incomplete”, stop the service and close the app. Install **v2026.12.26-2** once using the same method. Keep your existing `config.toml`. The fixed updater can replace the Library launcher even when the Kindle treats `documents` as a separate filesystem.

When the Kindle app opens, it checks [the latest stable release](https://github.com/iiroak/KindleScreenControl/releases/latest) over HTTPS in the background. Offline checks are silent. You can retry from **About → Check for updates**. Choose **Later** to skip the download or **Install update** to continue. Keep the reader awake, on Wi-Fi and disconnected from USB.

The app verifies the SHA-256 checksum and the package version before stopping the service. KPM installations use the installed package manager. USB and SSH installations take only the standalone files from the same package, without requiring KPM. Your `config.toml` stays in place. After installation, reopen the app from the Library and enable the service when needed. The standalone KUAL extension without the Kindle app and the computer CLI are updated separately.

## On-device control app (`ksc-ui`)

Open **Kindle Screen Control** from the Kindle Library for a standalone E-Ink UI (inspired by Jobman, zero KUAL dependency), bilingual in Spanish and English (auto-detected from the Kindle locale and configurable in `config.toml`):

- **Control del servicio**: enable, disable, or restart `kscd`, showing PID and URL.
- **Opciones y red**: choose port (`6789`, `8080`, `8888`, `9000`, or ±1/±10), network scope (**Red local (Wi-Fi)** or **Solo local (127.0.0.1)**), and rotation (`Automática`, `0°`, `90°`, `180°`, `270°`). `Automática` shows the framebuffer as apps draw it. The other values turn the capture and taps clockwise, and the viewer turns the device frame with them.
- **Seguridad (Token)**: enable/disable Bearer token auth and generate a readable E-Ink token (`XXXX-XXXX`).
- **Estado y registros**: view Wi-Fi IP, URL, firmware, kernel, battery, RAM, and live tail/clear of `/var/tmp/kscd.log`.
- Tap `×` to exit cleanly back to Kindle Home (also exits automatically on screensaver or USB mass storage).

Settings persist in `/mnt/us/kindle-screen-control/config.toml` and are respected by `bin/start.sh` and `ksc-ui`. Optional legacy KUAL wrappers (`kual/bin/start.sh`, `kual/bin/stop.sh`) automatically delegate to `/mnt/us/kindle-screen-control/bin/` when installed.

Open `http://<kindle-ip>:6789/` in a modern browser. The Spanish UI supports tapping, holding and dragging the screen. The scale selector controls transmitted PNG resolution. **Guardar captura** always downloads the full frame. Live updates pause in background tabs. **Registros** includes the previous Xorg log.

### 4. Use from CLI / AI Agents (`cli/ksc.py` + `cli/ksc_lib.py`)

Core HTTP/JSON commands use Python 3 stdlib only. `Pillow` is optional for `--grid`, 4-bit E-Ink quantization, WebP/JPEG output, and client-side resizing.

Install the global `ksc` symlink (`~/.local/bin/ksc`) and agent skill (`~/.agents/skills/kindle-screen-control`):

```bash
./scripts/install-agent-tools.sh
```

Configuration priority: CLI flags (`--url`, `--token`) > env (`KSC_URL`, `KSC_TOKEN`, `KSC_LOG`, `KSC_PRESET`) > `~/.config/ksc/config.json` (mode `600`) > defaults.

#### High-level agent debugging workflow

For a text-only check of the Amazon UI, run `ksc inspect` on its own. It reads the Kindle's built-in `xwininfo` output and returns JSON without capturing or transferring pixels. The separate `doctor` command includes an image probe.

`windows` lists top-level windows front to back. Each `box` is `[x, y, width, height]` in X11 screen pixels. `partial` marks windows clipped by the screen or covered in part by higher windows, assuming opaque rectangles. Window names such as `searchBar` identify regions. This cannot read button labels, confirm tap targets or see apps drawing directly to the framebuffer. The X11 layout can be stale when another app owns the screen.

```bash
export KSC_URL=http://<kindle-ip>:6789

# Diagnose connection, auth, framebuffer, touch bounds, white screen, and Pillow
ksc doctor
ksc info --compact
ksc config show

# Token-efficient capture saved under /tmp/ksc-shots with optional 0..1 coordinate grid
ksc snap --grid                          # default preset: agent (<=800px, 4-bit grayscale)
ksc snap --preset fast                   # <=512px, 4-bit grayscale
ksc snap --ncrop 0.0,0.75,1.0,0.25 --preset full   # full-res close-up of a region
ksc snap --format webp                   # lossy WebP for minimal size

# Single-turn loop: gesture -> E-Ink settle -> screenshot + log delta
ksc act tap 0.5 0.85 --norm --grid --log /mnt/us/sakurareader/sakura.log --log-grep error
ksc act swipe left --wait 3000 --settle 500 --no-shot

# Multi-step sequence in one call
ksc run --steps '[
  {"action":"tap","nx":0.5,"ny":0.5},
  {"action":"swipe","direction":"left","wait_change_ms":2000,"settle_ms":500}
]' --log /mnt/us/sakurareader/sakura.log --stop-on-no-change

# Byte-offset log cursors across deploys or manual steps
ksc logs /mnt/us/sakurareader/sakura.log --save-cursor before
ksc logs /mnt/us/sakurareader/sakura.log --since-cursor before --lines 100

# Clean temporary screenshots
ksc cleanup --all
```

#### Low-level primitive commands (still fully supported)

```bash
./cli/ksc.py info
./cli/ksc.py shot screen.png
./cli/ksc.py shot thumb.png --scale 0.5
./cli/ksc.py wait --timeout 5000 --settle 500
./cli/ksc.py tap 0.5 0.5 --norm --wait 2500 --settle 500
./cli/ksc.py hold 300 400 --duration 900 --wait 2000
./cli/ksc.py swipe left --wait 2000
./cli/ksc.py pinch --start-dist 120 --end-dist 420
./cli/ksc.py key power
./cli/ksc.py logs /mnt/us/sakurareader/sakura.log --lines 40 --grep error
```

See [skills/kindle-screen-control/SKILL.md](skills/kindle-screen-control/SKILL.md) for the agent playbook. Older `kscd` binaries without `settle_ms` or `since_bytes` fall back automatically client-side in `ksc_lib.py`.

## Browser console

The web viewer shows the Kindle browser's JavaScript console (`console.*` messages and uncaught errors). Open **Logs**, choose **Browser console** and select **Start capture**; then open the browser on the Kindle. New messages appear on their own. `ksc logs browser` reads the same messages, and `GET`/`POST /api/browser-console` (`{"enabled": true}`) reports or changes the capture.

The same switch is available over SSH from a checkout, without the daemon:

```bash
ssh root@<kindle-ip> 'sh -s on' < scripts/browser-console.sh
ssh root@<kindle-ip> 'sh -s off' < scripts/browser-console.sh
```

`on` prints the `ksc logs` command for your device. Both actions close the browser; reopen it from the Kindle. `off` or a reboot restores the original launcher. If the browser was already patched to start from another file, the script changes nothing. Every message appears as `INFO:CONSOLE`, DevTools is not available, and the log includes full page URLs. It stays in RAM and is emptied once it passes 2 MB.

Console capture was confirmed with these launcher options on a Paperwhite 12 with firmware 5.20.2. The launchers of the 10th and 11th generation firmware (5.18.1.1.1, 5.19.2 and 5.20.3) were checked offline only.

## REST API

| Method | Path | Purpose |
| --- | --- | --- |
| `GET` | `/` | Embedded live Web UI (SSE updates, tap, drag-swipe, hold, logs, info) |
| `GET` | `/api/health` | Liveness check |
| `GET` | `/api/info` | Device, firmware, kernel, `/dev/fb0`, touch capabilities, battery, system CPU usage, RAM, running apps |
| `GET` | `/api/inspect` | Amazon X11 window names, optional app IDs and pixel bounds. Returns 503 if unavailable, 404 on older daemons. |
| `GET` | `/api/screen` | PNG screenshot (`scale`, `crop=x,y,w,h`, `invert=1`, `rotate=0|90|180|270`, `If-None-Match` → `304`) |
| `GET` | `/api/screen/wait` | Poll until framebuffer hash changes (`since`, `timeout_ms`, `settle_ms`, `interval_ms`) |
| `GET` | `/api/events` | Server-Sent Events (`event: frame`) on changes and `event: heartbeat` after about 7 seconds of inactivity. Add `?metrics=1` for `event: metrics` about every 2 seconds |
| `POST` | `/api/tap` | `{"x","y"}` or `{"nx","ny"}`, optional `duration_ms`, `wait_change_ms`, `settle_ms` |
| `POST` | `/api/hold` | Same as tap, default `duration_ms: 800` |
| `POST` | `/api/swipe` | `{"x1","y1","x2","y2"}`, `{"nx1","ny1","nx2","ny2"}`, or `{"direction":"left|right|up|down","distance":0.6}`, optional `wait_change_ms`, `settle_ms` |
| `POST` | `/api/pinch` | Two-finger pinch/zoom (`nx, ny, start_dist, end_dist, duration_ms, steps`) |
| `POST` | `/api/key` | `{"key":"power|home|back|up|down|left|right|pageup|pagedown|enter"}` or `{"code":116}` |
| `POST` | `/api/repaint` | Safe UI/display refresh (`home`, `flash`, optional `wait_change_ms`, `settle_ms`; uses only installed tools and returns `501` if none exist) |
| `GET` | `/api/logs` | Tail files under `/mnt/us/`, `/var/log/`, `/tmp/`, or `dmesg` (`lines`, `grep`, `since_bytes`; returns `size` and `truncated` for byte-offset cursors) |

### Live screen updates

The browser listens to `/api/events` and requests a PNG only when needed. Viewers share framebuffer reads and compressed images at 100%, 75% and 50%. The poll interval starts at 120 ms and rises to 250, 500 and 1000 ms after 2, 5 and 15 seconds without changes. A remote input or a changed frame restores fast polling. A physical page turn after a long pause can take up to one polling interval to detect, plus capture time.

For incremental updates request `/api/screen?live=1&scale=1` (also `0.75` or `0.5`). Keep the returned `ETag` and send it in `If-None-Match` only when the corresponding image is still displayed at that scale.

| Response | Viewer action |
| --- | --- |
| 200 without `X-Frame-Rect` | Replace the whole image. This includes a missing or stale base, a size change, or a changed bounding box larger than half the screen. |
| 200 with `X-Frame-Rect` | Draw the PNG at `x,y` within the displayed image. The rectangle is `x,y,width,height` in scaled pixels. `X-Screen-Width` and `X-Screen-Height` describe the full image. |
| 204 | Keep the displayed pixels. The raw change disappeared during downscaling. |
| 304 | Keep the image and its validators unchanged. |

For a patch or a 204, check `X-Frame-Base` against the displayed `X-Frame-Hash`. If the base or dimensions differ, request a full PNG without `If-None-Match`. After applying a 200 or 204, store its new hash and ETag. The server retains one update per scale. Ordinary screenshots and requests using explicit rotation, crops, inversion or other scales always use the full-image path.

### CPU and memory

**Dispositivo** shows whole-device usage. The live view receives resource samples independently of display changes. Pausing the stream freezes the readings. Use the refresh button next to **Dispositivo** for a new snapshot.

`ksc.py info` and `GET /api/info` include `cpu_percent` and `memory.{used_kb,available_kb,total_kb}`. CPU is the busy fraction across all cores between two readings of `/proc/stat`, excluding idle and I/O wait. A standalone snapshot samples for at least 250 ms. Live events wrap the same fields in `metrics` and use the interval between samples. Used RAM is `MemTotal - MemAvailable` in KiB. Missing or invalid samples yield `null` for CPU or used RAM and a dash in the UI.

### Compatibility and error handling

- Tested on a Paperwhite 12 with firmware 5.20.2.0.1. Its `pt_mt` driver uses slot IDs 0 and 1 for injected contacts. Consult `input.supported_keys` before sending a key. The tested reader only advertises Power on its power device.
- `fb.rotate` in `/api/info` is the clockwise rotation applied to captures and taps, zero unless configured. `fb.driver_rotate` is the panel orientation reported by the driver. It is diagnostic only, because the framebuffer dimensions already include it.
- If a touchscreen axis cannot be read, `input.touch.estimated_x` or `estimated_y` is true. The fallback uses the unrotated framebuffer dimension for that axis. Check alignment on the device before automating taps.
- The viewer shows page buttons when available. `pageup` (104) and `pagedown` (109) use `input.page_keys` when detected separately. Page direction depends on orientation and reader settings. An explicit `--key` pins automatic routing to that one device.
- On `bd71828-pwrkey` devices with `/usr/bin/lipc-set-prop`, a named short power press uses the system power manager. An explicit `hold_ms`, numeric key code or device requests raw evdev. The response reports `via`. Sleep may disconnect Wi-Fi.
- Supply one pair of pixel coordinates or one normalized pair within 0–1. Conflicting gestures return HTTP 409. Gestures are limited to 10 seconds and swipes and pinches to 120 steps. Success means input was sent. `changed` reports the first observed pixel change, which can precede the final redraw. A failed read after input sets `wait_error`. Do not replay gestures automatically.
- Use `X-Frame-Hash` as `since` for waiting and `ETag` for conditional PNG requests. Discard cached hashes when upgrading from 0.1.0. Scale accepts 0.1–2.0. Crops start inside the rotated image and have positive dimensions. Output is grayscale.
- A white frame or missing Amazon UI may follow an Xorg crash. Check `/var/log/Xorg.0.log.old` and `/api/info` first. After exiting custom readers, the PW12 recovery script checks for stopped Amazon services and a recorded Xorg fault before starting the UI. It runs manually over SSH and never reboots the device.

```bash
ssh root@<kindle-ip> sh < scripts/recover-ui.sh
./cli/ksc.py shot recovered.png
```

## Security

The default listener on `0.0.0.0:6789` allows anyone who can reach it to view the screen, inject input and read permitted files. Use a trusted network. To keep the service private, run the binary with `--bind 127.0.0.1:6789` and use SSH forwarding. HTTP has no built-in TLS.

For authentication, set `KSCD_TOKEN` in the launch environment before starting the daemon. The web UI prompts for a token and uses a Bearer header. Choose literal entry for a custom token that looks like an eight-character Kindle code. The CLI reads `KSC_TOKEN` or `~/.config/ksc/config.json` (mode `600`, written with `ksc config set --token-stdin`). The API also accepts a legacy query token, which may be exposed in URLs. Browser requests with a foreign Origin are rejected.

## Local checks

```bash
cargo fmt --all --check
cargo test --workspace --locked
cargo clippy --workspace --locked --all-targets -- -D warnings
cargo build
python3 -m unittest discover -s tests -v
node --test tests/viewer.test.js
```

The Python tests use a temporary loopback listener and no physical device. On Linux, the stream tests compile a small fbdev shim with `cc` for the test process. The viewer tests use Node.js built-ins. See [the PW12 audit](docs/PW12.md) for earlier hardware results. The incremental stream has been tested locally with a simulated framebuffer.

## License

KindleScreenControl is a free, community-maintained project licensed under the
[GNU General Public License, version 3 only](LICENSE) (`GPL-3.0-only`).

If you redistribute the software, include the license and preserve the attribution
to [KindleScreenControl](https://github.com/iiroak/KindleScreenControl) specified
in [NOTICE](NOTICE) under GPLv3 section 7(b). If you distribute binaries, also
make the corresponding source for that exact version available under section 6.

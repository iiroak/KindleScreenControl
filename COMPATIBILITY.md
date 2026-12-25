# Compatibilidad de KindleScreenControl

El objetivo empieza en la **10.ª generación de Amazon** (2018) e incluye soporte preventivo hasta los lanzamientos de **2026**. [Amazon identifica los modelos y publica firmware por separado](https://digprjsurvey.amazon.com/csad/help/node/GKMQC26VQQMM8XSW?theme=light).

Para probar en un lector real y reportar resultados, sigue la [guía de pruebas paso a paso](TESTING.md).

## Leyenda de estado

- **Firmware inspeccionado:** se descargó, descifró (con `KindleTool`) y analizó la imagen `rootfs.img` y `boot.img` oficial de Amazon (kernel, ABI, `glibc`, módulos `.ko`, reglas `udev`, `Xorg`, `upstart`, `powerd`, `iptables`, `dmesg`).
- **Simulado:** pruebas unitarias Rust (`fb`, `input`, `delta`, `live`, `sysinfo`, `server`), integración HTTP con framebuffer simulado y emulación ARMv7 bajo QEMU (`cortex-a7` y `cortex-a9`).
- **Físico:** ejecutado en hardware real.

## Matriz por modelo (13 firmwares oficiales inspeccionados)

| Modelo (plataforma) | FW inspeccionado | Kernel | Pantalla en vertical | Display / Xorg | Módulos `.ko` táctiles / lápiz en firmware | Estado actual |
| --- | --- | --- | --- | --- | --- | --- |
| Kindle básica 10 (`jaeger` / `imx6sll_rex`) | `5.18.1.1.1` | `4.1.15-lab126` | 600 × 800 | `imx_drv.so`, `mxc_epdc_v2_fb.ko` | `cyttsp5*.ko`, `gt9xx-ts.ko` (`goodix-ts`) | Firmware + Simulado |
| Paperwhite 4, 10.ª (`moonshine` / `imx6sll_rex`) | `5.18.1.1.1` | `4.1.15-lab126` | 1072 × 1448 | `imx_drv.so`, `mxc_epdc_v2_fb.ko` | `cyttsp5*.ko`, `gt9xx-ts.ko` (`goodix-ts`) | Firmware + Simulado |
| Oasis 3, 10.ª (`stinger` / `imx7d_zelda`) | `5.18.2.1.1` | `4.1.15-lab126` | 1264 × 1680 | `imx_drv.so`, `mxc_epdc_v2_fb.ko` | `cyttsp5_*.ko` (core en kernel), `gpio-keys`, `max77796` | Firmware + Simulado |
| Kindle básica 11, 2022 (`cava` / `mt8110_bellatrix`) | `5.19.2` | `4.9.77-lab126` | 1072 × 1448 | `mtk_drv.so`, `hwtcon.ko`, `hwtcon_v2.ko` | `cyttsp5*.ko`, `goodix_core.ko`, `gt9xx-ts.ko`, `pt.ko` | Firmware + Simulado |
| Paperwhite 5, 11.ª (`malbec` / `mt8110_bellatrix`) | `5.19.2` | `4.9.77-lab126` | 1236 × 1648 | `mtk_drv.so`, `hwtcon.ko`, `hwtcon_v2.ko` | `cyttsp5*.ko`, `goodix_core.ko`, `gt9xx-ts.ko`, `pt.ko` | Firmware + Simulado |
| Kindle básica 11, 2024 | `5.20.3` | `4.9.77-lab126` | 1072 × 1448 | `mtk_drv.so`, `hwtcon*.ko` | `goodix_core.ko`, `pt.ko` | Firmware + Simulado |
| Paperwhite 6, 12.ª (`sangria` / `bellatrix4`) | `5.20.3` | `5.15.41-lab126` | 1272 × 1696 | `mtk_drv.so`, `hwtcon_v2.ko` | `pt.ko` (`pt_mt`), `focaltech_tp.ko` (`fts_ts`), `ili211x.ko` | **Físico** en `5.20.2.0.1` ([docs/PW12.md](docs/PW12.md)) + Firmware `5.20.3` |
| Colorsoft 2024 (`seabreeze` / `bellatrix4`) | `5.20.3` | `5.15.41-lab126` | 1272 × 1696* | `mtk_drv.so`, `hwtcon_v2.ko`, `RGB32` (24/32 bpp) | `pt.ko`, `focaltech_tp.ko`, `ili211x.ko` | Firmware + Simulado (escala de grises) |
| Scribe 2022 (`barolo` / `mt8110_bellatrix3`) | `5.20.3` | `4.9.77-lab126` | 1860 × 2480 | `mtk_drv.so`, `hwtcon.ko`, `hwtcon_v2.ko` | `pt.ko`, `goodix_core.ko`, `elants_hid_i2c.ko`; lápiz `wacom_i2c.ko` excluido | Firmware + Simulado (sin lápiz) |
| Scribe 2024 (`pisco` / `mt8110_bellatrix3`) | `5.20.3` | `4.9.77-lab126` | 1860 × 2480 | `mtk_drv.so`, `hwtcon.ko`, `hwtcon_v2.ko` | `pt.ko`, `goodix_core.ko`, `elants_hid_i2c.ko`; lápiz `wacom_i2c.ko` excluido | Firmware + Simulado (sin lápiz) |
| Kindle 2026 (`prosecco` / `platpo8`) | `5.20.3` | `5.15.41-lab126` | — | `mtk_drv.so`, `hwtcon_v2.ko` | `goodix_core.ko`, `pt.ko` | Firmware + Simulado |
| Paperwhite 2026 (`amaro` / `platao5`) | `5.20.3` | `5.15.41-lab126` | — | `mtk_drv.so`, `hwtcon_v2.ko` | `focaltech_tp.ko`, `ili211x.ko`, `pt.ko` | Firmware + Simulado |
| Colorsoft 2026 (`julep` / `platjp5`) | `5.20.3` | `5.15.41-lab126` | — | `mtk_drv.so`, `hwtcon_v2.ko`, `RGB32` (24/32 bpp) | `focaltech_tp.ko`, `ili211x.ko`, `pt.ko` | Firmware + Simulado (escala de grises) |

\* Las capturas de Colorsoft se entregan actualmente en escala de grises respetando los *bitfields* RGB/BGR reportados por `fbdev`. La resolución exacta de los modelos 2026 y Colorsoft se consulta dinámicamente en `/dev/fb0`.

## Hallazgos verificados en los 13 firmwares oficiales

- **CPU y ABI uniformes:** todos los modelos usan **ARMv7-A**, **VFPv3** y **hard-float** (`ld-linux-armhf.so.3`). La `libc` del sistema es `glibc 2.20` en `5.18`/`5.19` y `glibc 2.34` en `5.20.3`. El binario estático `armv7-unknown-linux-musleabihf` es compatible sin depender de la `glibc` del lector.
- **Servidor gráfico:** los 13 firmwares ejecutan **Xorg** (ninguno incluye Wayland, Weston ni Cage). En todos, `kppmainapp.conf` arranca `exec /app/bin/KPPMainApp`.
- **Formato de color (Colorsoft):** `/etc/upstart/makexconfig` configura `Depth 24 / TrueColor` y `FormatEPDC "RGB32"` cuando `color.enabled=true`. `src/fb.rs` ahora respeta los *bitfields* `red`/`green`/`blue` de `fb_var_screeninfo` para 16, 24 y 32 bpp, y contempla `grayscale == 2` (`GRAYSCALE_8BIT_INVERTED`).
- **Controladores táctiles y exclusiones (`src/input.rs`):** además de los conocidos (`pt_mt`, `goodix-ts`, `cyttsp*`, `zforce*`, `synaptics`, `fts`), se agregaron **`focaltech`**, **`ilitek`/`ili211`** y **`elants`/`elan`**. Se excluyen explícitamente **`WacomDigitizer`**, **`stylus-custom`**, **`gesture_tap`**, **`kindle-input-folio`** y **`kindle-input-pt`** (en selección principal y *fallback*). Para teclas de encendido se añadieron `pmic`, `mtk-kpd`, `mtk_kpd`, `max77696` y `max77796`.
- **`powerd`:** los 13 firmwares incluyen `powerButton` en `/usr/bin/powerd`. El desvío automático por `powerd` sigue limitado a `bd71828-pwrkey` (validado físicamente en PW12) hasta confirmar en hardware real el comportamiento en 10.ª y 11.ª generación.
- **`dmesg` e `iptables`:** `/bin/dmesg` existe en `5.18.x` y `5.19.x`, y **falta** en todos los `5.20.3` (donde `src/sysinfo.rs` ya cae en las líneas `kernel:` de `/var/log/messages`). `iptables` soporta `--check` (`-C`) en los 13 firmwares (`xtables-multi` `1.4.15` en 5.18/5.19 y `xtables-legacy-multi` en 5.20.3). BusyBox `v1.34.1` en 5.18/5.19 incluye `readlink`, `mktemp`, `nohup`, `pidof`, `killall`, `dmesg`, `timeout`, `flock`, `sha256sum`, `stat`, `awk`, `sed` y `grep`.

## Qué está comprobado sin lector físico

- Las [pruebas de entrada](src/input.rs) generan mapas de capacidades con palabras de 32 o 64 bits y verifican selección de panel (incluyendo `fts_ts`, `focaltech_tp`, `ilitek`, `ili211x`, `elants_hid_i2c`, `elan_ts`), exclusión de lápiz/accesorios (`WacomDigitizer`, `stylus-custom`, `kindle-input-folio`), límites por eje, identificadores de contacto, liberación y teclas separadas (`gpio-keys` para Oasis 3).
- Las [pruebas de framebuffer](src/fb.rs) y la [simulación HTTP](tests/test_compat.py) cubren 4, 8 (incluido `grayscale=2`), 16 (`RGB565` y `BGR565`), 24 y 32 bpp (`BGRA` y `RGB32`), rotación, *offsets*, recorte y mapeo de toques.
- `kscd --diag` emite el JSON de diagnóstico sin campo `ip` y `scripts/kindle/diag.sh` (o `kual/bin/diag.sh`) genera `/mnt/us/ksc-diag.txt` sanitizado.
- Compilación cruzada estática ARMv7 y ejecución de pruebas ARM + `kscd --diag` bajo `qemu-arm` con `cortex-a7` y `cortex-a9`. QEMU no ejecuta el firmware de Amazon, Xorg, el controlador E-Ink ni el gestor de energía.

## Validación pendiente en hardware real

Sigue la [guía de pruebas](TESTING.md) y usa la [plantilla de reporte](.github/ISSUE_TEMPLATE/device-compatibility.md). Los puntos críticos por confirmar físicamente son:

1. Alineación de toque en bordes si algún modelo reporta `estimated_x` o `estimated_y` en `true`.
2. Sentido de las teclas de página `104`/`109` en **Oasis 3** (en vertical y al girar).
3. Captura en **Colorsoft** (verificar si `fbdev` entrega `RGB32` o `BGR32` real y si se requiere soporte de color futuro).
4. Comportamiento de `power` (suspensión y despertar por `evdev` vs `powerd`) en 10.ª y 11.ª generación.
5. Interacción táctil capacitiva en **Scribe** verificando en `/proc/bus/input/devices` que se ignora `WacomDigitizer`.
6. El script `scripts/recover-ui.sh` sigue limitado al firmware `5.20.2.0.1` del PW12 y no se ha validado en otros lectores.

---
name: Reporte de compatibilidad de Kindle
about: Envía resultados de pruebas físicas de KindleScreenControl en tu modelo de Kindle
title: "[Compatibilidad] <Modelo> — FW <versión>"
labels: compatibility
assignees: ''
---

## Dispositivo
- **Modelo comercial:** <!-- ej. Kindle Basic 10, Paperwhite 4, Oasis 3, Basic 11 (2022/2024), Paperwhite 5, Paperwhite 6, Colorsoft, Scribe -->
- **Firmware (`/etc/prettyversion.txt`):** <!-- ej. 5.18.1.1.1 / 5.19.2 / 5.20.3 -->
- **Kernel (`uname -r`):** <!-- ej. 4.1.15-lab126 / 4.9.77-lab126 / 5.15.41-lab126 -->
- **Método de lanzamiento:** <!-- USB (.sh) / KPM / KUAL / SSH -->
- **Versión de `kscd`:** <!-- ej. 2026.12.25-3 -->

## Resultados de pruebas
Marca `OK`, `FALLO`, `N/A` o `No probado`:

| Prueba | Estado | Notas |
| --- | --- | --- |
| `kscd --diag` (JSON válido, touch correcto) | | |
| Captura de pantalla (orientación y polaridad) | | |
| `estimated_x` / `estimated_y` en `false` | | |
| Tap en el centro | | |
| Tap en bordes/esquinas | | |
| Hold (pulsación larga) | | |
| Swipe (4 direcciones) | | |
| Pinch (zoom 2 dedos) | | |
| Botones de página (Oasis: 104 / 109 y sentido) | | |
| Botón Power / suspensión (`via`: `powerd` / `evdev`) | | |
| Registros / `dmesg` | | |
| KOReader / SakuraReader (sin X11) | | |

## Observaciones
<!-- Describe si necesitaste --rotate, --touch, --key, o cualquier fallo de Xorg/interfaz. -->

## Diagnóstico sanitizado (`/mnt/us/ksc-diag.txt`)
> Elimina direcciones IP, números de serie, credenciales, tokens y datos de lectura antes de enviar.

```text
Pegar aquí la salida de: sh /mnt/us/kindle-screen-control/bin/diag.sh
```

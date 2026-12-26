# Guía de pruebas en Kindle físico

Esta guía permite probar **KindleScreenControl (`kscd` 2026.12.25-4)** en cualquier Kindle desde la **10.ª generación** (2018) en adelante y enviar un informe limpio y útil, sin exponer tu IP ni números de serie.

> **Estado actual:** los binarios están verificados contra la ABI y estructura de **13 firmwares oficiales de Amazon** (10.ª gen a 2026) y emulados en ARMv7 (`cortex-a7` y `cortex-a9`). Solo el **Paperwhite 12 (PW6)** tiene pruebas físicas previas ([docs/PW12.md](docs/PW12.md)).

## 1. Requisitos previos

- Kindle con jailbreak y capacidad de ejecutar scripts/apps externas (por ejemplo **KUAL**, lanzador de `documents/*.sh`, **KPM** o **SSH**).
- PC o móvil en la misma red Wi-Fi (para abrir el visor web).
- Acceso físico al lector durante las pruebas (especialmente antes de probar suspensión/encendido).

## 2. Instalación rápida

Elige **una** de las tres opciones:

### Opción A — Paquete USB (`KindleScreenControl-v2026.12.25-4-kindle.zip`)
1. Conecta el Kindle por USB.
2. Descomprime `KindleScreenControl-v2026.12.25-4-kindle.zip` directamente en la raíz del Kindle (`/mnt/us/`), de modo que queden:
   - `/mnt/us/kindle-screen-control/bin/{kscd,ksc-ui,start.sh,stop.sh,status.sh,diag.sh}`
   - `/mnt/us/documents/KindleScreenControl.sh`
3. Expulsa el Kindle de forma segura y abre **Kindle Screen Control** desde la Biblioteca.

### Opción B — KPM (`kindle-screen-control_2026.12.25-4_kindlehf.kpkg`)
Con KPM instalado, copia el archivo sin descomprimir a la raíz de la unidad. Expúlsala y ejecuta en el Kindle lo siguiente.

```sh
/var/local/kmc/bin/kpm install file:///mnt/us/kindle-screen-control_2026.12.25-4_kindlehf.kpkg
/var/local/kmc/bin/kpm launch kindle-screen-control
```

Cierra la aplicación y ábrela también desde la Biblioteca. Verifica que una actualización mediante KPM conserve `config.toml`. La desinstalación completa elimina ese archivo.

### Opción C — SSH / KUAL
```bash
# Desde el repositorio en tu PC (con dist/kscd y dist/ksc-ui compilados):
./scripts/deploy-kindle.sh <IP_DEL_KINDLE>
```
Para arrancar o detener:
```bash
ssh root@<IP_DEL_KINDLE> '/mnt/us/kindle-screen-control/bin/start.sh'
ssh root@<IP_DEL_KINDLE> '/mnt/us/kindle-screen-control/bin/stop.sh'
```
Si usas KUAL, copia `kual/` en `/mnt/us/extensions/kindle-screen-control/` junto con `dist/kscd` en `bin/kscd`.

### Comprobar el actualizador

1. Abre **Acerca de → Buscar actualizaciones** con Wi-Fi y comprueba el estado de la versión. Sin conexión, la consulta manual debe mostrar un aviso y el arranque normal debe seguir funcionando.
2. Cuando haya una publicación estable posterior, abre la aplicación y pulsa **Más tarde**. Verifica que la versión y el servicio siguen iguales.
3. Repite la consulta, acepta la actualización y mantén el dispositivo encendido sin conectar USB. Vuelve a abrir la aplicación desde la Biblioteca, comprueba la nueva versión, los ajustes y el servicio detenido. En una instalación KPM, comprueba también la versión en el gestor.
4. En USB/SSH, comprueba en el Kindle que el lanzador de `documents` coincide con `bin/library.sh` del paquete y que no quedan archivos `.ksc-update-*` en `documents`. El sistema de archivos del lector puede rechazar movimientos a esa carpeta con `EXDEV`.
5. Habilita el servicio y comprueba que se siguen aplicando el modo de red, el puerto y la autenticación. No adjuntes el código ni el archivo de configuración al informe.

## 3. Generar el informe de diagnóstico (`ksc-diag.txt`)

**Antes** de reportar un problema (o incluso si todo funciona), genera el diagnóstico sanitizado (elimina IP y líneas `U: Uniq=`):

- **Modo standalone/SSH:**
  ```bash
  sh /mnt/us/kindle-screen-control/bin/diag.sh
  ```
- **Desde KUAL:** menú **KindleScreenControl → Generate diagnostic report**.
- **Solo JSON por consola:**
  ```bash
  /mnt/us/kindle-screen-control/bin/kscd --diag
  ```

El archivo se guarda en `/mnt/us/ksc-diag.txt` (accesible por USB en la raíz del Kindle). Revísalo antes de publicarlo.

## 4. Lista de comprobaciones

Marca cada punto como `OK`, `FALLO` o `N/A`:

1. **Arranque y diagnóstico (`kscd --diag`)**:
   - ¿Muestra `fb` con resolución, `bpp` y `pixel_format` esperados?
   - ¿El campo `input.touch` apunta al panel táctil del dedo (y **no** a `WacomDigitizer`, `stylus-custom`, `gesture_tap` ni `kindle-input-folio`)?
   - ¿`estimated_x` o `estimated_y` salen en `true`? (Si sí, anótalo y comprueba bordes y esquinas).
   - En **Oasis 3**, ¿aparece `input.page_keys` y `pageup`/`pagedown` en `input.supported_keys`?
   - En **Scribe**, ¿aparece el panel táctil capacitivo y se excluye `WacomDigitizer`?
2. **Captura de pantalla (`http://<IP>:6789/` o `./cli/ksc.py shot`)**:
   - ¿La imagen coincide con lo que se ve en la pantalla física?
   - ¿La orientación es correcta? Si está girada, prueba `--rotate 0|90|180|270`.
   - ¿El contraste/polaridad es correcto (texto negro sobre fondo blanco)? En **Colorsoft**, verifica que la conversión a escala de grises sea legible.
3. **Interacción táctil (usa un libro o menú de prueba)**:
   - **Toque (`tap`)** en el centro: ¿abre el menú de lectura?
   - **Toque en esquinas/bordes**: ¿la posición coincide exactamente con el cursor en el visor?
   - **Pulsación larga (`hold`)**: ¿selecciona palabra o abre menú contextual?
   - **Deslizamiento (`swipe`)**: ¿pasa página correctamente en las 4 direcciones?
   - **Pinza (`pinch`)**: ¿hace zoom si el panel reporta `mt_b` con `max_slots >= 1`?
   - Si el lector admite rotación, repite toque y deslizamiento en horizontal.
4. **Teclas físicas**:
   - **Oasis 3**: prueba **Pág. arriba (104)** y **Pág. abajo (109)** y anota el sentido real (si avanzan o retroceden según la orientación).
   - **Botón de encendido (`power`)** *(al final, con acceso físico)*: ¿entra y sale de suspensión? ¿Indica `"via": "powerd"` o `"via": "evdev"`? Ten en cuenta que la suspensión puede cortar el Wi-Fi.
5. **Lectores externos** *(opcional)*:
   - Si usas **KOReader** o **SakuraReader**, comprueba captura y toque mientras X11 está detenido.
6. **Registros**:
   - Abre la pestaña **Registros** en la web y comprueba `Xorg.0.log`, `Sistema` y `Kernel (dmesg)` (en firmware 5.20.x `dmesg` se extrae automáticamente de `/var/log/messages`).

## 5. Si algo falla

- **Pantalla blanca o sin interfaz de Amazon**: consulta `/var/log/Xorg.0.log.old` antes de reiniciar. El script `scripts/recover-ui.sh` está **limitado** al firmware `5.20.2.0.1` del PW12; no lo ejecutes en otros modelos sin adaptarlo.
- **No responde al toque**: envía el contenido de `/mnt/us/ksc-diag.txt` e indica si `kscd --touch /dev/input/eventX` manual lo resuelve.
- **No abre el puerto 6789**: comprueba que `config.toml` no esté en `bind_mode = "local"` y revisa `/var/tmp/kscd.log`.

## 6. Plantilla rápida para reportar resultados

Usa la plantilla de GitHub `.github/ISSUE_TEMPLATE/device-compatibility.md` o copia este bloque:

```markdown
- **Modelo comercial:** (ej. Kindle Paperwhite 4, Oasis 3, Scribe 2024...)
- **Firmware:** (ej. 5.18.1.1.1 / 5.19.2 / 5.20.3)
- **Kernel:** (de `ksc-diag.txt`)
- **Lanzador:** USB (.sh) / KPM / KUAL / SSH
- **Resultados:**
  - `kscd --diag` y selección de touch: OK / FALLO
  - Captura (orientación / polaridad / escala): OK / FALLO
  - Tap centro y bordes: OK / FALLO
  - Hold: OK / FALLO
  - Swipe: OK / FALLO
  - Pinch: OK / FALLO / N/A
  - Botones de página (Oasis): OK / FALLO / N/A (anotar sentido)
  - Botón Power / reanudación: OK / FALLO / No probado (indicar `via`)
  - Registros / `dmesg`: OK / FALLO
  - KOReader / SakuraReader: OK / FALLO / No probado
- **Notas / problemas observados:**
- **Diagnóstico (`ksc-diag.txt`):** (pegar aquí, ya sanitizado)
```

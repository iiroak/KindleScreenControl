# KindleScreenControl

**Controla un Kindle con jailbreak desde el navegador o la terminal.** Puedes ver la pantalla, tocar y deslizar sobre ella, guardar capturas y consultar los registros del lector desde tu ordenador o móvil.

![Visor web de KindleScreenControl con la biblioteca del Kindle, los controles de gestos y las estadísticas del dispositivo](docs/images/kindle-screen-control.png)

El control táctil sigue funcionando cuando una aplicación de tinta electrónica detiene X11, el sistema gráfico de la interfaz de Kindle. Esto resulta útil al depurar lectores como SakuraReader. Si un menú deja de responder, puedes repetir el gesto que reproduce el fallo, comprobar qué dibujó la aplicación y leer los mensajes que generó.

[English](README.md) · [Instalación](#instalación) · [Primer uso](#primer-uso) · [Terminal](#terminal) · [API](#api) · [Cómo funciona](#cómo-funciona) · [Cómo contribuir](#cómo-contribuir)

## Compatibilidad

Necesitas un Kindle con **jailbreak** y un método para ejecutar aplicaciones externas. Para la instalación por USB, tu lanzador debe reconocer scripts `.sh` en la carpeta `documents`. Puedes usar el visor web sin instalar Python ni otras herramientas en el ordenador.

| Evidencia | Alcance |
| --- | --- |
| Pruebas en un Kindle físico | Paperwhite de 12.ª generación (PW6), firmware `5.20.2.0.1`. Se probaron la interfaz de Amazon y SakuraReader. |
| Análisis de compatibilidad | Se inspeccionaron 13 firmwares oficiales de modelos a partir de la 10.ª generación. Faltan pruebas físicas en los demás modelos y con KOReader. |
| Pruebas locales | Capturas con un framebuffer simulado, peticiones HTTP, gestos simulados, cliente de terminal y visor web. |

Las capturas muestran en escala de grises la imagen que el sistema prepara en memoria, incluso en Colorsoft. Para comprobar si quedan rastros de la página anterior en el panel de tinta electrónica, hay que mirar el lector.

Consulta la [matriz por modelo y firmware](COMPATIBILITY.md) y los [resultados en el Paperwhite](docs/PW12.md).

## Instalación

La versión **2026.12.26-2** usa la fecha local de Santiago. Las revisiones del mismo día llevan un guion y un número consecutivo. Los Kindle de 11.ª y 12.ª generación comparten binarios ARMv7 hard-float. Esta publicación y los scripts de KPM aún requieren pruebas físicas.

Elige un solo método porque los tres comparten archivos. Guarda una copia de `config.toml` antes de cambiar de método. Comprueba la descarga con [SHA256SUMS](https://github.com/iiroak/KindleScreenControl/releases/download/v2026.12.26-2/SHA256SUMS). Usa una red de confianza. De forma predeterminada, cualquier persona que alcance el puerto 6789 puede controlar el lector.

### Por USB

1. Descarga [KindleScreenControl-v2026.12.26-2-kindle.zip](https://github.com/iiroak/KindleScreenControl/releases/download/v2026.12.26-2/KindleScreenControl-v2026.12.26-2-kindle.zip) o [compila desde el código](#compilar-para-kindle).
2. Conecta el Kindle por USB y descomprime el ZIP en la raíz de la unidad. Comprueba que `documents/KindleScreenControl.sh` y `kindle-screen-control/bin/` queden directamente bajo esa raíz.
3. Expulsa el Kindle de forma segura y abre **Kindle Screen Control** desde la Biblioteca.

### Por KPM

Con [KPM](https://github.com/KindleModding/KPM) instalado, copia [kindle-screen-control_2026.12.26-2_kindlehf.kpkg](https://github.com/iiroak/KindleScreenControl/releases/download/v2026.12.26-2/kindle-screen-control_2026.12.26-2_kindlehf.kpkg) a la raíz de la unidad **sin descomprimir**. Expulsa la unidad y ejecuta estos comandos en una terminal del Kindle.

```sh
/var/local/kmc/bin/kpm install file:///mnt/us/kindle-screen-control_2026.12.26-2_kindlehf.kpkg
/var/local/kmc/bin/kpm launch kindle-screen-control
```

El acceso de la Biblioteca ejecuta el mismo comando de inicio. Las actualizaciones de KPM conservan `config.toml`. Para quitar la aplicación y su configuración, ejecuta `/var/local/kmc/bin/kpm uninstall kindle-screen-control`.

### Por SSH

[Compila los binarios](#compilar-para-kindle) o copia `kscd` y `ksc-ui` de `kindle-screen-control/bin/` del ZIP a `dist/` en tu copia del repositorio. Verifica la clave del lector, sustituye `IP_DEL_KINDLE` por su dirección y detén el servicio antes de actualizar.

```bash
ssh root@IP_DEL_KINDLE sh < scripts/kindle/stop.sh
./scripts/deploy-kindle.sh IP_DEL_KINDLE
```

Abre la aplicación en la Biblioteca. La [guía de pruebas](TESTING.md) también explica el arranque sin interfaz y la instalación con KUAL.

## Actualizar desde el Kindle

Si tu versión no reconoce revisiones con guion o si una instalación USB/SSH de `2026.12.25-1` o `2026.12.25-2` muestra «Update incomplete», detén el servicio y cierra la app. Instala **v2026.12.26-2** una vez por el mismo método y conserva tu `config.toml`. El actualizador corregido puede reemplazar el acceso de la Biblioteca aunque el Kindle trate `documents` como otro sistema de archivos.

Al abrir la aplicación, el Kindle consulta en segundo plano la [última publicación estable de GitHub](https://github.com/iiroak/KindleScreenControl/releases/latest) por HTTPS. Si no hay conexión, puedes seguir usando la aplicación. Para repetir la consulta, abre **Acerca de → Buscar actualizaciones**.

Si hay una versión nueva, elige **Más tarde** para omitir la descarga o **Instalar actualización** para continuar. Mantén el lector encendido, conectado a Wi-Fi y sin conectar el cable USB. La aplicación verifica la suma SHA-256 y la versión del paquete antes de detener el servicio. Las instalaciones KPM usan el gestor de paquetes. Las de USB y SSH extraen solo los archivos necesarios del mismo paquete y funcionan sin KPM.

Se conserva `config.toml`. Al terminar, vuelve a abrir la aplicación desde la Biblioteca y habilita el servicio cuando lo necesites. El cliente del ordenador y la extensión KUAL sin aplicación se actualizan por separado.

## Primer uso

> [!WARNING]
> Por defecto, el servicio escucha en `0.0.0.0:6789` sin pedir código. Cualquiera que pueda conectarse puede ver la pantalla, enviar gestos y leer archivos de las rutas permitidas. Activa el código antes de iniciar el servicio y usa una red de confianza. HTTP transmite el código y los datos sin cifrar. Evita exponer el puerto a Internet.

1. Conecta el Kindle y tu ordenador o móvil a la misma red Wi-Fi.
2. En el Kindle, abre **Seguridad (Código)** y pulsa **Habilitar código**. Anota el código que aparece en pantalla.
3. En **Control del servicio**, pulsa **Habilitar servicio**. Abre en el navegador la dirección que muestra el Kindle e introduce el código.
4. Cierra la app de control con **×** para volver a Inicio. En el navegador, pulsa sobre **Biblioteca** y comprueba que la imagen cambia. Mantén pulsado para una pulsación larga o arrastra para deslizar.
5. Para terminar, vuelve a abrir la app en el Kindle y pulsa **Deshabilitar servicio**. Cerrar la app o la pestaña del navegador deja el servicio activo.

Si configuraste un token personalizado con un formato parecido al código del Kindle, marca la opción de usarlo sin cambiar su formato.

En el visor, **Guardar captura** descarga un PNG a resolución completa aunque hayas reducido la escala de transmisión. Abre **Dispositivo** para consultar batería, CPU y memoria, o **Registros** para investigar un fallo.

Si tienes SSH configurado y prefieres cifrar la conexión, selecciona **Opciones y red → Solo local (127.0.0.1)** antes de habilitar el servicio. Con el puerto predeterminado, ejecuta en tu ordenador `ssh -N -L 6789:127.0.0.1:6789 root@IP_DEL_KINDLE` y abre `http://127.0.0.1:6789/` mientras el túnel esté activo.

### Si algo falla

- **El navegador no conecta.** Comprueba que el servicio esté activo y que la dirección y el puerto coincidan con los de la app. Para acceder directamente por Wi-Fi, selecciona **Red local** en las opciones de red.
- **Los toques quedan desplazados.** Revisa la rotación y consulta `/api/info`. Si `input.touch.estimated_x` o `estimated_y` vale `true`, el servidor tuvo que estimar los límites de ese eje. Comprueba las esquinas antes de automatizar gestos.
- **La captura sale en blanco.** Revisa la pantalla física y el registro anterior de Xorg en **Registros**. La [auditoría del Paperwhite](docs/PW12.md) describe un caso en el que el servidor seguía respondiendo tras fallar la interfaz de Amazon.

## Terminal

El cliente [`cli/ksc.py`](cli/ksc.py) usa Python 3 y su biblioteca estándar para las operaciones básicas. Ejecuta estos ejemplos en Bash desde la raíz del repositorio. Sustituye `IP_DEL_KINDLE` por la dirección del lector y escribe el código tal como aparece en pantalla, incluido el guion.

```bash
export KSC_URL=http://IP_DEL_KINDLE:6789
read -rsp 'Código del Kindle: ' KSC_TOKEN && echo
export KSC_TOKEN
python3 cli/ksc.py doctor
python3 cli/ksc.py shot /tmp/kindle.png
```

`doctor` comprueba la conexión, la autenticación, la captura y la detección del panel táctil. Abre el PNG para confirmar la orientación antes de automatizar gestos.

### Consultar las ventanas de Amazon sin imágenes

Con la URL y el código configurados, ejecuta solo `python3 cli/ksc.py inspect`. Consulta `GET /api/inspect` y devuelve JSON sin capturar ni transmitir píxeles. El diagnóstico `doctor` sí solicita una imagen de prueba.

El Kindle usa su propio `xwininfo` para listar las ventanas de delante hacia atrás. Cada `box` contiene `[x, y, ancho, alto]` en píxeles de X11. El campo `partial` indica que otra ventana tapa parte del rectángulo o que se sale de la pantalla. El cálculo supone ventanas opacas.

Nombres como `searchBar` ayudan a localizar zonas. No identifican los botones interiores ni sus textos. En apps que dibujan directamente en el framebuffer puede seguir apareciendo la interfaz de Amazon que quedó debajo. Si X11 no ofrece datos compatibles, el servidor devuelve 503. Las versiones anteriores sin esta ruta devuelven 404.

### Reproducir un fallo al pasar de página

Abre un libro en el Kindle y ejecuta el siguiente comando. Enviará un deslizamiento hacia la izquierda, esperará hasta 3 segundos a que cambie la imagen y buscará 500 ms de estabilidad antes de guardar la captura.

```bash
python3 cli/ksc.py act swipe left --wait 3000 --settle 500
```

El JSON de respuesta indica si cambió la imagen (`changed`) y si se estabilizó (`settled`). Si el gesto llegó al lector pero la pantalla sigue igual, revisa la captura antes de repetirlo. Para incluir solo los mensajes nuevos de la aplicación, añade `--log /mnt/us/sakurareader/sakura.log` si usas SakuraReader.

Las capturas automáticas se guardan en `/tmp/ksc-shots`. Con Pillow puedes añadir una cuadrícula mediante `snap --grid` o exportar a WebP y JPEG. Al terminar, ejecuta `unset KSC_TOKEN`.

Para integrar el control en tus propias pruebas puedes importar [`ksc_lib.py`](cli/ksc_lib.py). El [instalador opcional](scripts/install-agent-tools.sh) crea enlaces a `ksc` en `~/.local/bin/` y a la [guía para agentes](skills/kindle-screen-control/SKILL.md) en `~/.agents/skills/`.

## Consola del navegador

El visor web muestra la consola JavaScript del navegador del Kindle (mensajes `console.*` y errores no capturados). Abre **Registros**, elige **Consola del navegador** y pulsa **Activar captura**; después abre el navegador en el Kindle. Los mensajes nuevos aparecen solos. `ksc logs browser` lee los mismos mensajes, y `GET`/`POST /api/browser-console` (`{"enabled": true}`) consulta o cambia la captura.

El mismo interruptor se puede usar por SSH desde una copia del repositorio, sin el servicio:

```bash
ssh root@<ip-del-kindle> 'sh -s on' < scripts/browser-console.sh
ssh root@<ip-del-kindle> 'sh -s off' < scripts/browser-console.sh
```

`on` muestra el comando `ksc logs` para tu equipo. Ambas acciones cierran el navegador; vuelve a abrirlo desde el Kindle. `off` o un reinicio restauran el arranque original. Si el navegador ya estaba parcheado para arrancar desde otro archivo, no cambia nada. Todos los mensajes salen como `INFO:CONSOLE`, no hay DevTools y el registro incluye las URL completas. Vive en memoria y se vacía al pasar de 2 MB.

La captura se comprobó con estas opciones de arranque en un Paperwhite 12 con firmware 5.20.2. Los arranques de 10.ª y 11.ª generación (5.18.1.1.1, 5.19.2 y 5.20.3) solo se revisaron sin el equipo.

## API

El visor y la terminal usan la misma API HTTP. Para una primera comprobación, `GET /api/health` responde incluso sin código. Si activaste la protección, envía la cabecera `Authorization: Bearer <código>` en las demás peticiones a `/api/`. Evita incluir el código en la URL.

| Método | Ruta | Uso |
| --- | --- | --- |
| GET | `/api/info` | Consultar firmware, kernel, pantalla, ejes táctiles y teclas disponibles. |
| GET | `/api/inspect` | Consultar las ventanas X11 de Amazon y sus coordenadas sin capturar imágenes. |
| GET | `/api/screen` | Obtener un PNG. Admite escala, recorte, rotación e inversión. |
| GET | `/api/screen/wait` | Esperar un cambio usando el valor de `X-Frame-Hash` como parámetro `since`. |
| GET | `/api/events` | Recibir avisos de cambio por Server-Sent Events (SSE). Con `?metrics=1` incluye métricas. |
| POST | `/api/tap`, `/api/hold`, `/api/swipe`, `/api/pinch` | Enviar un toque, una pulsación larga, un deslizamiento o una pinza. |
| POST | `/api/key`, `/api/repaint` | Enviar una tecla admitida o solicitar un refresco de pantalla. |
| GET | `/api/logs` | Leer el final de un archivo de `/mnt/us/`, `/var/log/` o `/tmp/`, o consultar `dmesg`. |

Por ejemplo, `POST /api/tap` acepta el cuerpo JSON `{"nx":0.5,"ny":0.5,"wait_change_ms":3000,"settle_ms":500}` para tocar el centro de la pantalla. También puedes usar `x` e `y` en píxeles. Si hay otro gesto en curso, el servidor responde con HTTP `409`.

## Cómo funciona

### Qué cambia frente a `screenControlHF`

La herramienta anterior enviaba los gestos a través de X11. Cuando una aplicación tomaba el control de la pantalla y detenía X11, se perdía esa vía de entrada. KindleScreenControl usa directamente los dispositivos de Linux para capturar la imagen y enviar los gestos.

| | `screenControlHF` | KindleScreenControl |
| --- | --- | --- |
| Captura | Biblioteca `libframebuffer_utils` | Lectura de `/dev/fb0` y conversión a PNG |
| Entrada táctil | XTest sobre X11 | Eventos `evdev` en `/dev/input/event*` |
| Automatización | Coordenadas en la petición a `/screen` | API JSON, espera de cambios y lectura de registros |
| Distribución | Binario cerrado con dependencias del sistema | Código abierto y binarios estáticos para ARMv7 |

### Del toque a la captura

1. El [visor web](src/web/) integrado, escrito en HTML, CSS y JavaScript, convierte la posición del puntero en coordenadas relativas. El [servidor en Rust](src/server.rs) recibe la petición.
2. [`input.rs`](src/input.rs) traduce esas coordenadas según la rotación y los límites del panel táctil. En ARM de 32 bits construye eventos de 16 bytes para respetar el formato que espera el kernel.
3. [`fb.rs`](src/fb.rs) lee la zona visible de la memoria de vídeo. [`live.rs`](src/live.rs) comparte las lecturas entre clientes y reduce la frecuencia de consulta cuando la imagen permanece quieta.
4. Al detectar un cambio, el servidor avisa al visor por SSE. El navegador solicita un PNG y, cuando conserva la imagen anterior, puede recibir únicamente el rectángulo que cambió.

La [app del Kindle](ksc-ui/) está escrita en Rust y Slint. Permite gestionar el servicio `kscd` en español o inglés y guarda los ajustes en `/mnt/us/kindle-screen-control/config.toml`.

### De la versión 0.1.0 a la 2026.12.26-2

Durante las pruebas en el Paperwhite se observó que algunos toques aparecían en Linux pero Xorg los ignoraba. La versión 2026.12.26-2 reutiliza los identificadores de contacto del controlador `pt_mt` al levantar el dedo. La [auditoría](docs/PW12.md) documenta cómo se comprobó el cambio y qué fallos de Xorg siguen sin explicación.

Esta versión también incorpora la app de control en el lector, paquetes USB y KPM, actualizaciones parciales de imagen y el comando `act` para reunir gesto, captura y registros. Si mantienes un cliente de la 0.1.0, descarta los valores de `X-Frame-Hash` guardados al actualizar.

## Cómo contribuir

Consulta la [guía de contribución](CONTRIBUTING.md). Para comunicar vulnerabilidades usa el [canal privado](SECURITY.md).

**Con un Kindle**, lo más útil es comprobar un modelo pendiente. Sigue la [guía de pruebas](TESTING.md) y abre una incidencia con la [plantilla de compatibilidad](.github/ISSUE_TEMPLATE/device-compatibility.md). Incluye modelo, firmware, método de instalación y resultado de cada prueba. Revisa `ksc-diag.txt`, las capturas y los registros antes de compartirlos. Retira códigos, direcciones IP, números de serie y contenido personal.

**Sin un Kindle**, puedes reproducir problemas del servidor, el cliente o el visor en Linux. Para proponer un cambio, describe los pasos para reproducir el problema, el resultado esperado y el observado. Incluye una prueba de regresión cuando corresponda e indica en el pull request qué verificaste en simulación y qué comprobaste en hardware.

### Pruebas locales

Necesitas Rust con Cargo, `rustfmt` y Clippy, Python 3, un compilador de C (`cc`) y Node.js. Las pruebas de integración arrancan el servidor en la interfaz local y simulan la pantalla.

```bash
cargo fmt --all --check
cargo test --workspace --locked
cargo clippy --workspace --locked --all-targets -- -D warnings
cargo build
python3 -m unittest discover -s tests -v
node --test tests/viewer.test.js
```

### Compilar para Kindle

Necesitas Bash, Docker, Python 3, `file` y `sha256sum`. Ejecuta ambos scripts desde la raíz del repositorio.

```bash
./scripts/build-arm.sh
./scripts/package-release.sh
```

El primer script compila `kscd` y `ksc-ui` para `armv7-unknown-linux-musleabihf`. El segundo genera el ZIP para USB y el paquete KPM v2 en `dist/`, junto con `SHA256SUMS`. El empaquetado funciona sin conexión. Para usar la [herramienta oficial de Kindle Modding](https://kindlemodding.org/kindle-dev/kpm/creating-a-package.html), define `KPM_HELPER` con la ruta de [kpm-helper.py](https://github.com/KindleModding/KPM/blob/4800e09412ceee6cc85ca924dc13fb27ba867d9b/kpm-helper.py) antes del segundo comando. Esta opción requiere Python 3.12 o superior.

## Licencia

KindleScreenControl se distribuye bajo [GNU GPL versión 3 únicamente](LICENSE) (`GPL-3.0-only`). [NOTICE](NOTICE) recoge la atribución que debes conservar al redistribuirlo. Las fuentes Liberation incluidas en la app tienen su propia [licencia SIL Open Font License 1.1](ksc-ui/assets/fonts/OFL-Liberation.txt).

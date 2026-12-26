// SPDX-License-Identifier: GPL-3.0-only
// See NOTICE for the attribution requirement under GPLv3 section 7(b).
'use strict';
const $ = id => document.getElementById(id);
const img = $('screen');
const live = $('auto');
const buttons = document.querySelectorAll('.group button');
// Body dimensions in mm. Side and top insets are fractions measured from
// front views. Derive the bottom bezel from the native pixel aspect ratio.
const PAPERWHITES = {
  10: {w:1072, h:1448, mm:116, height:167, inches:6, side:.105, top:.118, radius:31, color:'#27879b'},
  11: {w:1236, h:1648, mm:125, height:174, inches:6.8, side:.079, top:.056, radius:29, color:'#a0b4a5'},
  12: {w:1272, h:1696, mm:127.6, height:176.7, inches:7, side:40/520, top:40/720, radius:41, color:'#21877f'}
};
const REQUEST_TIMEOUT_MS = 10000;
const STREAM_WATCHDOG_MS = 20000;
const RECONNECT_DELAY_MS = 3000;
const INFO_POLL_MS = 30000;
const NOTICE_MS = 5000;
const SWIPE_THRESHOLD_PX = 35;
const HOLD_THRESHOLD_MS = 550;
const TOKEN_STORAGE_KEY = 'ksc.token';
const PAPER_STORAGE_KEY = 'ksc.paper';

function storageGet(key, fallback = '') {
  try {
    const value = localStorage.getItem(key);
    return value === null ? fallback : value;
  } catch { return fallback; }
}
function storageSet(key, value) {
  try {
    if (value) localStorage.setItem(key, value);
    else localStorage.removeItem(key);
  } catch { /* Storage may be disabled; state still works for this tab. */ }
}

// Spanish is the source language. Keep the catalog in the embedded asset so
// offline Kindles and the preview use exactly the same translations.
const english = {
  "Modelo del visor": "Viewer model",
  "Automático": "Automatic",
  "Simulación": "Simulation",
  "Resolución sin identificar": "Unrecognized resolution",
  "Por resolución": "By resolution",
  "Turquesa": "Turquoise",
  "Salvia": "Sage",
  "Configuración": "Settings",
  "Acento de la interfaz": "Interface accent",
  "Azul original": "Original blue",
  "Usar color del Kindle": "Match Kindle color",
  "Color de acento": "Accent color",
  "Acento hexadecimal": "Accent hex color",
  "Aplicar color a": "Apply color to",
  "Solo el borde": "Edge only",
  "Borde y marco": "Edge and bezel",
  "Color del Kindle": "Kindle color",
  "Negro": "Black",
  "Blanco": "White",
  "Frambuesa": "Raspberry",
  "Rosa": "Pink",
  "Personalizado": "Custom",
  "Rojo": "Red",
  "Verde": "Green",
  "Azul": "Blue",
  "Color hexadecimal": "Hex color",
  "Restablecer configuración": "Reset settings",
  "Listo": "Done",
  "Idioma": "Language",
  "Ancho del visor": "Viewer width",
  "Arrastra para ajustar el ancho. Doble clic para restablecer.": "Drag to adjust the width. Double-click to reset.",
  "Guardar captura": "Save screenshot",
  "Guardar captura PNG": "Save PNG screenshot",
  "Guardar captura a resolución completa": "Save full-resolution screenshot",
  "Conectando": "Connecting",
  "Esperando imagen…": "Waiting for image…",
  "En vivo": "Live",
  "Escala": "Scale",
  "50 %": "50%",
  "75 %": "75%",
  "100 %": "100%",
  "Controles": "Controls",
  "Deslizar": "Swipe",
  "Izquierda": "Left",
  "Derecha": "Right",
  "Arriba": "Up",
  "Abajo": "Down",
  "Acercar": "Zoom in",
  "Alejar": "Zoom out",
  "Teclas del Kindle": "Kindle buttons",
  "Pág. arriba": "Page up",
  "Pág. abajo": "Page down",
  "Inicio": "Home",
  "Atrás": "Back",
  "Encendido": "Power",
  "Dispositivo": "Device",
  "En ejecución": "Running",
  "Detalles técnicos": "Technical details",
  "Almacenamiento": "Storage",
  "Espacio disponible": "Available storage",
  "RAM disponible": "Available RAM",
  "Registros": "Logs",
  "Actividad (CLI / API)": "Activity (CLI / API)",
  "Consola del navegador": "Browser console",
  "Activar captura": "Start capture",
  "Desactivar captura": "Stop capture",
  "La captura está desactivada.": "Capture is off.",
  "Sin mensajes todavía. Abre una página en el navegador del Kindle.": "No messages yet. Open a page in the Kindle browser.",
  "La consola no está disponible en este equipo. ": "The console is not available on this device. ",
  "No se pudo cambiar la captura. ": "Could not change the capture. ",
  "Activar o desactivar la captura cierra el navegador del Kindle; vuelve a abrirlo. El registro incluye las direcciones de las páginas.": "Starting or stopping capture closes the Kindle browser; open it again. The log includes page addresses.",
  "Sin actividad registrada todavía.": "No activity recorded yet.",
  "Fallos de SakuraReader": "SakuraReader crashes",
  "Xorg anterior": "Previous Xorg",
  "Sistema": "System",
  "Actualizar": "Refresh",
  "Acceso al Kindle": "Kindle access",
  "Introduce el código mostrado en": "Enter the code shown under",
  "Seguridad": "Security",
  "en tu Kindle.": "on your Kindle.",
  "Conectar": "Connect",
  "Pantalla remota": "Remote screen",
  "Pantalla del Kindle": "Kindle screen",
  "Resolución de la captura en el visor": "Screenshot resolution in the viewer",
  "Efecto papel": "Paper effect",
  "Actualizar pantalla": "Refresh screen",
  "Ampliar visor": "Expand viewer",
  "Controles y estado del lector": "Reader controls and status",
  "Actualizar información": "Refresh information",
  "Archivo": "File",
  "Filtrar líneas": "Filter lines",
  "Salida del registro": "Log output",
  "Código de acceso": "Access code",
  "Usar un token personalizado sin cambiar su formato": "Use a custom token exactly as entered",
  "Ocultar código": "Hide code",
  "Mostrar u ocultar código": "Show or hide code",
  "Mostrar código": "Show code",
  "Mostrar controles": "Show controls",
  "El Kindle devuelve una pantalla blanca. ": "The Kindle is returning a blank screen. ",
  "Xorg está activo, pero no se detecta la interfaz de Amazon. ": "Xorg is running, but the Amazon interface was not detected. ",
  "Revisa el registro anterior de Xorg.": "Check the previous Xorg log.",
  "Acceso restringido": "Access restricted",
  "Código incorrecto. Revisa el código en tu Kindle.": "Incorrect code. Check the code on your Kindle.",
  "Se necesita un token.": "An access token is required.",
  "Error HTTP ": "HTTP error ",
  " de ": " of ",
  "Pantalla": "Screen",
  "Panel táctil": "Touchscreen",
  "Servidor": "Server",
  "Dirección": "Address",
  "Batería": "Battery",
  "Rotación": "Rotation",
  "Entrada": "Input",
  "Teclas": "Buttons",
  "Vista": "View",
  "No disponible en este Kindle": "Unavailable on this Kindle",
  "No disponible": "Unavailable",
  "No se pudo leer la información. ": "Could not load device information. ",
  "Falta la imagen de referencia.": "Missing reference image.",
  "El Kindle devuelve una pantalla blanca. Revisa los registros de Xorg.": "The Kindle is returning a blank screen. Check the Xorg logs.",
  "En pausa": "Paused",
  "Conectado": "Connected",
  "Sincronizando": "Syncing",
  "Reconectando": "Reconnecting",
  "Sin imagen actual": "No current image",
  "Sin imagen": "No image",
  "No se pudo actualizar la pantalla. ": "Could not refresh the screen. ",
  "Gesto rechazado": "Gesture rejected",
  "Gesto enviado. No se pudo comprobar la pantalla.": "Gesture sent. Could not check the screen.",
  "Gesto enviado. La pantalla no cambió.": "Gesture sent. The screen did not change.",
  "No se pudo confirmar el envío. ": "Could not confirm delivery. ",
  "¿Pulsar el botón de encendido? El Kindle podría suspender el Wi-Fi.": "Press the power button? The Kindle may suspend Wi-Fi.",
  "PNG no válido": "Invalid PNG",
  "Error al guardar. ": "Could not save the screenshot. ",
  "Leyendo…": "Loading…",
  "No hay líneas para este filtro.": "No lines match this filter.",
  "No se pudo leer el registro. ": "Could not read the log. ",
  "Cargando": "Charging",
  "Descargando": "Discharging",
  "Carga completa": "Full",
  "Sin cargar": "Not charging",
  "Desconocido": "Unknown"
};
const LANGUAGE_KEY = 'ksc.language';
const savedLanguage = storageGet(LANGUAGE_KEY);
const browserLanguage = /^en(-|$)/i.test(globalThis.navigator?.language || '') ? 'en' : 'es';
let language = ['es', 'en'].includes(savedLanguage) ? savedLanguage : browserLanguage;

function t(source) {
  return language === 'en' && Object.hasOwn(english, source) ? english[source] : source;
}

function batteryStatus(value) {
  const states = {charging:'Cargando', discharging:'Descargando', full:'Carga completa',
    'not charging':'Sin cargar', unknown:'Desconocido'};
  const key = value?.toLowerCase();
  return Object.hasOwn(states, key) ? t(states[key]) : value;
}

// Bind only the initial markup. Never translate device data, logs or user input.
const bindings = [];
function bindMarkup(root) {
  const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
  while (walker.nextNode()) {
    const node = walker.currentNode;
    const original = node.data;
    const key = original.trim();
    if (Object.hasOwn(english, key)) {
      bindings.push(() => { node.data = original.replace(key, t(key)); });
    }
  }
  for (const attr of ['title', 'aria-label', 'placeholder']) {
    for (const node of root.querySelectorAll('[' + attr + ']')) {
      const key = node.getAttribute(attr);
      if (Object.hasOwn(english, key)) bindings.push(() => node.setAttribute(attr, t(key)));
    }
  }
}

let currentStatus = 'Conectando';
let lastMetrics;
let percentFormat;
function applyLanguage() {
  percentFormat = new Intl.NumberFormat(language, {maximumFractionDigits: 1});
  document.documentElement.lang = language;
  updateModel();
  for (const update of bindings) update();
  for (const select of document.querySelectorAll('.language')) select.value = language;
  $('status').textContent = t(currentStatus);
  $('empty').textContent = t(viewError ? 'Sin imagen' : 'Esperando imagen…');
  if ($('authError').textContent) $('authError').textContent = t('Código incorrecto. Revisa el código en tu Kindle.');
  if ($('token').type === 'password') $('toggleToken').setAttribute('aria-label', t('Mostrar código'));
  if (document.body.classList.contains('focus')) {
    $('focus').title = t('Mostrar controles');
    $('focus').setAttribute('aria-label', $('focus').title);
  }
  if (lastMetrics) renderMetrics(lastMetrics);
  if (info) renderInfo();
  else if ($('runningApps').textContent !== '—') $('runningApps').textContent = t('No disponible');
  if ($('logPanel').open) logs();
  $('notice').hidden = true;
  updateControls();
}

function changeLanguage(value) {
  language = value === 'en' ? 'en' : 'es';
  storageSet(LANGUAGE_KEY, language);
  applyLanguage();
}

const urlToken = new URLSearchParams(location.search).get('token') || '';
let token = urlToken || storageGet(TOKEN_STORAGE_KEY);
if (urlToken) {
  storageSet(TOKEN_STORAGE_KEY, urlToken);
  history.replaceState(null, '', location.pathname);
}
let info, frame, stream, retryTimer, noticeTimer;
let online = false, loading = false, pending = null, busy = false;
let pointer = null;
let viewError = false;

function diagnose() {
  const apps = info?.running_apps || [];
  const missing = apps.includes('Xorg') && !apps.some(name =>
    ['KPPMainApp', 'luajit', 'sakurareader', 'koreader'].includes(name));
  const warning = $('warning');
  warning.hidden = !frame?.white && !missing;
  if (!warning.hidden) {
    warning.textContent = (frame?.white ? t('El Kindle devuelve una pantalla blanca. ') : '')
      + (missing ? t('Xorg está activo, pero no se detecta la interfaz de Amazon. ') : '')
      + t('Revisa el registro anterior de Xorg.');
  }
}


function notice(message) {
  clearTimeout(noticeTimer);
  $('notice').textContent = message;
  $('notice').hidden = false;
  noticeTimer = setTimeout(() => $('notice').hidden = true, NOTICE_MS);
}

function status(message, state = '') {
  currentStatus = message;
  $('status').textContent = t(message);
  $('status').dataset.state = state;
}

// Keep tokens out of image and event URLs. A timeout covers the response body too.
async function request(path, {body, png, etag, signal = AbortSignal.timeout(REQUEST_TIMEOUT_MS)} = {}) {
  const headers = {'X-Ksc-Client': 'web'};
  if (token) headers.Authorization = 'Bearer ' + token;
  if (etag) headers['If-None-Match'] = etag;
  const options = {headers, signal, cache: 'no-store'};
  if (body) {
    headers['Content-Type'] = 'application/json';
    options.method = 'POST';
    options.body = JSON.stringify(body);
  }
  const res = await fetch('/api/' + path, options);
  if (res.status === 401) {
    stopStream();
    online = false;
    updateControls();
    storageSet(TOKEN_STORAGE_KEY, '');
    status('Acceso restringido', 'error');
    $('authError').textContent = token ? t('Código incorrecto. Revisa el código en tu Kindle.') : '';
    if (!$('auth').open) $('auth').showModal();
    if (token) {
      $('token').value = token;
      $('token').select();
    }
    throw new Error(t('Se necesita un token.'));
  }
  if (res.status === 304 && etag) return null;
  if (!res.ok) {
    const data = await res.json().catch(() => ({}));
    throw new Error(data.error || t('Error HTTP ') + res.status);
  }
  if (png) return {blob: res.status === 204 ? null : await res.blob(), headers: res.headers};
  if (path.startsWith('events?')) return res.body;
  return res.json();
}

function rows(id, values) {
  const list = $(id);
  list.replaceChildren();
  for (const [name, value] of values) {
    const label = document.createElement('dt');
    const text = document.createElement('dd');
    label.textContent = name;
    text.textContent = value || '—';
    list.append(label, text);
  }
}

function showUsage(id, percent) {
  const valid = Number.isFinite(percent) && percent >= 0 && percent <= 100;
  const label = valid ? percentFormat.format(percent) + (language === 'en' ? '%' : ' %') : '—';
  $(id + 'Value').textContent = label;
}

function renderStorage(storage) {
  const {total_bytes: total, used_bytes: used, available_bytes: free} = storage || {};
  const valid = n => Number.isSafeInteger(n) && n >= 0 && n <= total;
  const gb = bytes => percentFormat.format(bytes / 1e9);
  const unavailable = t('No disponible');
  const known = valid(total) && total > 0;
  $('storageUsage').textContent = known && valid(used)
    ? gb(used) + t(' de ') + gb(total) + ' GB · ' + percentFormat.format(100 * used / total)
      + (language === 'en' ? '%' : ' %')
    : unavailable;
  $('storageFree').textContent = known && valid(free)
    ? free > 0 && free < 1e9 ? percentFormat.format(free / 1e6) + ' MB' : gb(free) + ' GB'
    : unavailable;
}

function renderMetrics(metrics) {
  lastMetrics = metrics;
  const {cpu_percent, memory} = metrics;
  showUsage('cpu', cpu_percent);
  const valid = memory?.total_kb > 0 && Number.isFinite(memory.used_kb);
  showUsage('ram', valid ? 100 * memory.used_kb / memory.total_kb : null);
  $('ramSize').textContent = valid
    ? Math.round(memory.used_kb / 1024) + t(' de ') + Math.round(memory.total_kb / 1024) + ' MiB · '
    : '';
  $('ramFree').textContent = valid && Number.isFinite(memory.available_kb)
    ? Math.round(memory.available_kb / 1024) + ' MiB'
    : '—';
}

function renderFrameMeta() {
  diagnose();
  if (!info) return;
  const view = $('techView');
  const hash = $('techHash');
  if (view) view.textContent = frame ? frame.width + ' × ' + frame.height + ' px' : '—';
  if (hash) hash.textContent = frame?.hash || '—';
}

const modelOverride = $('modelOverride');
const savedModel = storageGet('ksc.model');
modelOverride.value = Object.hasOwn(PAPERWHITES, savedModel) ? savedModel : 'auto';
let sourceCanvas = img;
let contentWidth = 1, contentHeight = 1;

function detectPaperwhite(width, height) {
  return Object.keys(PAPERWHITES).find(key => {
    const p = PAPERWHITES[key];
    return p.w === Math.min(width, height) && p.h === Math.max(width, height);
  });
}

function activeModel() {
  if (modelOverride.value !== 'auto') return modelOverride.value;
  return detectPaperwhite(info?.fb?.width, info?.fb?.height) ||
    detectPaperwhite(frame?.width / frame?.scale, frame?.height / frame?.scale);
}

// Keep a native backing image for delta updates. Only the display canvas
// is resampled. Gestures and downloaded screenshots use the real device.
function presentModel() {
  if (!frame) return;
  if (modelOverride.value === 'auto') {
    contentWidth = contentHeight = 1;
    if (sourceCanvas !== img) {
      img.width = frame.width;
      img.height = frame.height;
      img.getContext('2d').drawImage(sourceCanvas, 0, 0);
      sourceCanvas = img;
    }
    return;
  }
  if (sourceCanvas === img) {
    sourceCanvas = document.createElement('canvas');
    sourceCanvas.width = frame.width;
    sourceCanvas.height = frame.height;
    sourceCanvas.getContext('2d').drawImage(img, 0, 0);
  }
  const p = PAPERWHITES[modelOverride.value];
  const landscape = frame.width > frame.height;
  const w = Math.round((landscape ? p.h : p.w) * frame.scale);
  const h = Math.round((landscape ? p.w : p.h) * frame.scale);
  if (img.width !== w || img.height !== h) {
    img.width = w;
    img.height = h;
  }
  const ctx = img.getContext('2d');
  const factor = Math.min(w / frame.width, h / frame.height);
  const dw = frame.width * factor, dh = frame.height * factor;
  contentWidth = dw / w;
  contentHeight = dh / h;
  ctx.fillStyle = '#fff';
  ctx.fillRect(0, 0, w, h);
  ctx.drawImage(sourceCanvas, (w - dw) / 2, (h - dh) / 2, dw, dh);
}

// Clockwise turn of the whole device. A rotated capture turns the case with it.
// A natively landscape framebuffer does not say which way the reader is held, so
// place its lower bezel on the right.
function caseTurn() {
  const fb = info?.fb;
  const turn = ((fb?.rotate || 0) + (fb?.width > fb?.height ? 270 : 0)) % 360;
  if (!frame) return turn;
  // The frame is newer than the polled info, so its shape wins.
  const landscape = frame.width > frame.height;
  return (turn % 180 === 90) === landscape ? turn : landscape ? 270 : 0;
}

let lastModel;
function updateModel() {
  const model = activeModel();
  const p = PAPERWHITES[model || '12'];
  const manual = modelOverride.value !== 'auto';
  const label = !model ? t('Resolución sin identificar') :
    (manual ? t('Simulación') : t('Por resolución')) + ' · Paperwhite ' + model;
  $('modelDescription').textContent = label + (model ? ' · ' + p.inches + '″ · ' + p.w + ' × ' + p.h + ' px' : '');
  const reader = $('reader');
  const width = 1 - 2 * p.side;
  const ratio = p.mm / p.height;
  const height = width * ratio * p.h / p.w;
  const bottom = 1 - height - p.top;
  const logo = 1 - bottom * .57;
  const turn = caseTurn();
  const sideways = turn % 180 === 90;
  const portraitRatio = frame && !model
    ? Math.min(frame.width, frame.height) / Math.max(frame.width, frame.height) * height / width : ratio;
  reader.style.setProperty('--ratio', sideways ? 1 / portraitRatio : portraitRatio);
  reader.style.setProperty('--turn', turn + 'deg');
  reader.dataset.sideways = sideways;
  // CSS insets run top, right, bottom, left. Each quarter turn shifts them by one.
  const insets = [p.top, p.side, bottom, p.side];
  const quarter = turn / 90;
  reader.style.setProperty('--glass-inset',
    insets.map((_, i) => insets[(i - quarter + 4) % 4] * 100 + '%').join(' '));
  const radii = [p.radius / 5.2 + '%', p.radius / 7.2 + '%'];
  reader.style.setProperty('border-radius', (sideways ? radii.reverse() : radii).join(' / '));
  const key = model || '12';
  if (key === lastModel) return;
  lastModel = key;
  reader.dataset.model = key;
  reader.style.setProperty('--size', p.height / PAPERWHITES[12].height);
  reader.style.setProperty('--logo-y', logo * 100 + '%');
  document.querySelectorAll('#caseShape rect').forEach((rect, i) => rect.setAttribute('rx', p.radius - i * 1.8));
  $('graphite').setAttribute('cx', key === '11' ? '.47' : '.19');
  $('modelPreview').style.setProperty('aspect-ratio', ratio);
  $('modelPreview').style.setProperty('--relative-width', p.mm / PAPERWHITES[12].mm);
  for (const id of ['previewPaper', 'previewArt']) {
    const node = $(id);
    node.setAttribute('x', 520 * p.side);
    node.setAttribute('y', 720 * p.top);
    node.setAttribute('width', 520 * width);
    node.setAttribute('height', 720 * height);
  }
  $('previewPaper').setAttribute('rx', key === '10' ? 0 : key === '11' ? 5 : 9);
  $('previewMark').setAttribute('y', 720 * logo - 12);
  if (!storageGet('ksc.case')) setCaseColor('');
}

modelOverride.onchange = () => {
  storageSet('ksc.model', modelOverride.value === 'auto' ? '' : modelOverride.value);
  updateModel();
  presentModel();
};

function renderInfo() {
  diagnose();
  if (!info) return;
  updateModel();
  const {fb, input, battery} = info;
  const touch = input?.touch;
  const capacity = battery?.capacity;
  $('ip').textContent = info.ip || location.hostname;
  $('percent').textContent = capacity == null ? '—' : capacity + (language === 'en' ? '%' : ' %');
  $('charge').setAttribute('width', Math.max(0, Math.min(13, (capacity || 0) * .13)));
  $('battery').title = batteryStatus(battery?.status) || '';
  renderStorage(info.storage);
  $('runningApps').textContent = info.running_apps?.join(', ') || '—';
  rows('technical', [
    ['Firmware', info.firmware?.replace(/\s*\(~~otaVersion~~\)/, '')],
    [t('Pantalla'), fb && [fb.width + ' × ' + fb.height + ' px', fb.bpp + ' bpp'].join(' · ')],
    [t('Panel táctil'), touch && touch.name + ' (' + touch.protocol.toUpperCase().replace('_', '-') + ')'],
    [t('Servidor'), 'kscd ' + info.version],
    [t('Dirección'), location.host],
    ['Kernel', info.kernel + ' (' + info.arch + ')'],
    [t('Batería'), batteryStatus(battery?.status)],
    ['Framebuffer', fb && fb.device + ' (' + fb.id + ')'],
    [t('Rotación'), fb && fb.rotate + '°'],
    [t('Entrada'), touch?.device],
    [t('Teclas'), [...new Set([input?.power_key?.device, input?.page_keys?.device].filter(Boolean))].join(', ')],
    [t('Vista'), frame && frame.width + ' × ' + frame.height + ' px'],
    ['Hash', frame?.hash]
  ]);
  const list = $('technical');
  if (list?.children) {
    const dds = [...list.children].filter(el => el.tagName === 'DD');
    if (dds.length >= 2) {
      dds[dds.length - 2].id = 'techView';
      dds[dds.length - 1].id = 'techHash';
    }
  }
}

function updateControls() {
  const touch = info?.input?.touch;
  $('pageKeys').hidden = !info?.input?.supported_keys?.some(key => key === 'pageup' || key === 'pagedown');
  for (const button of buttons) {
    const {key, zoom} = button.dataset;
    const supported = key ? info?.input?.supported_keys?.includes(key)
      : zoom ? touch?.protocol === 'mt_b' && touch.max_slots >= 1 : !!touch;
    button.disabled = !online || !supported || busy;
    button.title = info && !supported ? t('No disponible en este Kindle') : '';
  }
  img.style.cursor = online && touch && !busy ? 'crosshair' : 'default';
}

async function loadInfo() {
  if ($('reloadInfo').disabled || $('auth').open) return;
  $('reloadInfo').disabled = true;
  try {
    info = await request('info');
    renderMetrics(info);
    renderInfo();
    updateControls();
  } catch (e) {
    if (!info) $('runningApps').textContent = t('No disponible');
    if (!$('auth').open) notice(t('No se pudo leer la información. ') + e.message);
  } finally {
    $('reloadInfo').disabled = false;
  }
}

async function drawFrame(scale, base) {
  const response = await request('screen?scale=' + scale + '&live=1', {png:true, etag:base?.etag});
  if (!response || scale !== $('scale').value) return;
  const {blob, headers} = response;
  const rect = headers.get('X-Frame-Rect');
  const next = {scale, etag:headers.get('ETag'), hash:headers.get('X-Frame-Hash'),
    white:headers.get('X-Screen-White') === '1'};
  if (rect !== null || !blob) {
    if (!base) throw new Error(t('Falta la imagen de referencia.'));
    if (frame !== base || headers.get('X-Frame-Base') !== base.hash ||
        Number(headers.get('X-Screen-Width')) !== sourceCanvas.width ||
        Number(headers.get('X-Screen-Height')) !== sourceCanvas.height) return drawFrame(scale, null);
    if (!blob) {
      frame = {...base, ...next};
      return;
    }
  }
  const bitmap = await createImageBitmap(blob);
  try {
    if (scale !== $('scale').value) return;
    const ctx = sourceCanvas.getContext('2d');
    if (rect !== null) {
      const [x, y, w, h] = rect.split(',').map(Number);
      if (!Number.isInteger(x) || !Number.isInteger(y) || x < 0 || y < 0 ||
          w !== bitmap.width || h !== bitmap.height || x + w > sourceCanvas.width || y + h > sourceCanvas.height) {
        return drawFrame(scale, null);
      }
      ctx.drawImage(bitmap, x, y);
    } else {
      sourceCanvas.width = bitmap.width;
      sourceCanvas.height = bitmap.height;
      ctx.drawImage(bitmap, 0, 0);
    }
    frame = {...next, width:sourceCanvas.width, height:sourceCanvas.height};
  } finally {
    bitmap.close();
  }
}

// Keep only the latest notification. The PNG in flight may already include it.
async function refresh(hash = '') {
  if ($('auth').open) return;
  if (loading) { pending = hash; return; }
  const scale = $('scale').value;
  const base = frame?.scale === scale ? frame : null;
  if (online && hash && hash === base?.hash) return;
  loading = true;
  $('reload').disabled = true;
  try {
    await drawFrame(scale, base);
    if (scale !== $('scale').value) return;
    img.hidden = false;
    $('empty').hidden = true;
    updateModel();
    if (frame !== base) presentModel();
    viewError = false;
    online = true;
    if (frame !== base && frame.white) {
      notice(t('El Kindle devuelve una pantalla blanca. Revisa los registros de Xorg.'));
      loadInfo();
    }
    if (!live.checked) status('En pausa');
    else if (stream?.ready) status('Conectado', 'ok');
    else status(stream ? 'Sincronizando' : 'Reconectando', 'connecting');
    renderFrameMeta();
  } catch (e) {
    online = false;
    if (!$('auth').open) {
      viewError = true;
      status('Sin imagen actual', 'error');
      $('empty').textContent = t('Sin imagen');
      notice(t('No se pudo actualizar la pantalla. ') + e.message);
      if (live.checked && !document.hidden) reconnect();
    }
  } finally {
    loading = false;
    $('reload').disabled = false;
    updateControls();
    if (pending !== null) {
      const next = pending;
      pending = null;
      refresh(next);
    }
  }
}

function stopStream() {
  clearTimeout(retryTimer);
  stream?.abort();
  stream = null;
}

function reconnect() {
  stopStream();
  if (!live.checked || document.hidden || $('auth').open) return;
  renderMetrics({});
  if (!viewError) status('Reconectando', 'connecting');
  online = false;
  updateControls();
  retryTimer = setTimeout(connect, RECONNECT_DELAY_MS);
}

// The daemon sends one JSON data line per frame or heartbeat, at most 8 s apart.
async function connect() {
  stopStream();
  if (document.hidden || $('auth').open) return;
  if (!live.checked) { status('En pausa'); return; }
  const current = new AbortController();
  stream = current;
  const watchdog = () => setTimeout(() => current.abort(), STREAM_WATCHDOG_MS);
  let timer = watchdog();
  try {
    const body = await request('events?metrics=1&activity=1', {signal: current.signal});
    const reader = body.pipeThrough(new TextDecoderStream()).getReader();
    let buffer = '';
    while (stream === current) {
      const {done, value} = await reader.read();
      if (done) break;
      buffer += value;
      const lines = buffer.split('\n');
      buffer = lines.pop();
      for (const line of lines) {
        if (!line.startsWith('data:')) continue;
        const {hash, metrics, activity} = JSON.parse(line.slice(5));
        if (metrics) {
          if (stream === current) renderMetrics(metrics);
          continue;
        }
        if (activity) {
          if (stream === current) appendActivity(activity);
          continue;
        }
        clearTimeout(timer);
        timer = watchdog();
        if (stream !== current) return;
        if (!current.ready) loadInfo();
        current.ready = true;
        if (loading || !online || hash !== frame?.hash || frame?.scale !== $('scale').value) refresh(hash);
        else status('Conectado', 'ok');
      }
    }
  } catch {
    // A sleeping Kindle can drop Wi-Fi without closing the HTTP stream.
  } finally {
    clearTimeout(timer);
    if (stream === current) {
      reconnect();
      if (!current.ready) {
        loadInfo();
        refresh();
      }
    }
  }
}

async function send(action, body) {
  if (!online || busy) return;
  busy = true;
  const displayed = frame;
  updateControls();
  try {
    const result = await request(action, {body});
    if (!result.ok) throw new Error(result.error || t('Gesto rechazado'));
    if (result.wait_error) notice(t('Gesto enviado. No se pudo comprobar la pantalla.'));
    if (result.changed === false) notice(t('Gesto enviado. La pantalla no cambió.'));
    // Allow the SSE notification to win, including a newer frame from another gesture.
    setTimeout(() => {
      if (document.hidden || frame !== displayed || pending !== null) return;
      if (!result.hash && stream?.ready) return;
      if (!live.checked) refresh();
      else if (!result.hash || result.hash !== frame?.hash) refresh(result.hash);
    }, 320);
  } catch (e) {
    notice(t('No se pudo confirmar el envío. ') + e.message);
  } finally {
    busy = false;
    updateControls();
  }
}

function point(event) {
  const rect = img.getBoundingClientRect();
  const clamp = n => Math.max(0, Math.min(n, 1));
  const nx = clamp(((event.clientX - rect.left) / rect.width - .5) / contentWidth + .5);
  const ny = clamp(((event.clientY - rect.top) / rect.height - .5) / contentHeight + .5);
  const fb = info?.fb;
  const rotated = fb?.rotate % 180 === 90;
  const x = Math.round(nx * ((rotated ? fb.height : fb?.width) - 1));
  const y = Math.round(ny * ((rotated ? fb.width : fb?.height) - 1));
  if (fb) $('coords').textContent = 'X ' + x + '   Y ' + y;
  return {nx, ny, x, y};
}

function mark(p) {
  const dot = $('touchMark');
  dot.style.left = ((p.nx - .5) * contentWidth + .5) * 100 + '%';
  dot.style.top = ((p.ny - .5) * contentHeight + .5) * 100 + '%';
  dot.hidden = false;
}
function cancelPointer() { pointer = null; $('touchMark').hidden = true; }
img.oncontextmenu = e => e.preventDefault();
img.onpointerdown = e => {
  if (!e.isPrimary || e.button !== 0 || !online || busy || !info?.input?.touch) return;
  img.setPointerCapture(e.pointerId);
  pointer = {...point(e), id: e.pointerId, time: performance.now()};
  mark(pointer);
};
img.onpointermove = e => {
  const p = point(e);
  if (pointer?.id === e.pointerId) mark(p);
};
img.onpointercancel = img.onlostpointercapture = e => {
  if (pointer?.id === e.pointerId) cancelPointer();
};
img.onpointerup = e => {
  if (pointer?.id !== e.pointerId) return;
  const start = pointer;
  cancelPointer();
  const end = point(e);
  const ms = Math.round(performance.now() - start.time);
  const wait_change_ms = 1200;
  if (Math.hypot(end.x - start.x, end.y - start.y) > SWIPE_THRESHOLD_PX) {
    send('swipe', {nx1:start.nx, ny1:start.ny, nx2:end.nx, ny2:end.ny,
      duration_ms:Math.min(800, Math.max(ms, 120)), wait_change_ms});
  } else {
    send(ms >= HOLD_THRESHOLD_MS ? 'hold' : 'tap', {nx:start.nx, ny:start.ny,
      duration_ms:ms >= HOLD_THRESHOLD_MS ? Math.min(ms, 3000) : 55, wait_change_ms});
  }
};

for (const button of buttons) {
  const {key, dir, zoom} = button.dataset;
  button.onclick = () => {
    if (key) {
      if (key !== 'power' || confirm(t('¿Pulsar el botón de encendido? El Kindle podría suspender el Wi-Fi.'))) send('key', {key});
    }
    if (dir) send('swipe', {direction:dir, duration_ms:250, wait_change_ms:1200});
    if (zoom) send('pinch', {nx:.5, ny:.5, start_dist:zoom === 'in' ? 120 : 420, end_dist:zoom === 'in' ? 420 : 120});
  };
}

$('save').onclick = async () => {
  $('save').disabled = true;
  try {
    const {blob} = await request('screen', {png:true});
    if (!blob || blob.type !== 'image/png') throw new Error(t('PNG no válido'));
    const link = document.createElement('a');
    link.href = URL.createObjectURL(blob);
    link.download = 'kindle-' + Date.now() + '.png';
    link.click();
    setTimeout(() => URL.revokeObjectURL(link.href), 5000);
  } catch (e) { notice(t('Error al guardar. ') + e.message); }
  finally { $('save').disabled = false; }
};

const MAX_LOG_LINES = 500;
let logRequest;
let logPlaceholder = true;
function appendActivity(entry) {
  if (!entry?.line || !$('logPanel').open || $('path').value !== 'activity') return;
  const filter = $('grep').value;
  if (filter && !entry.line.includes(filter)) return;
  const output = $('logs');
  const nearBottom = output.scrollHeight - output.scrollTop - output.clientHeight < 40;
  if (logPlaceholder) {
    output.textContent = entry.line;
    logPlaceholder = false;
  } else {
    const lines = output.textContent ? output.textContent.split('\n') : [];
    lines.push(entry.line);
    if (lines.length > MAX_LOG_LINES) lines.splice(0, lines.length - MAX_LOG_LINES);
    output.textContent = lines.join('\n');
  }
  if (nearBottom) output.scrollTop = output.scrollHeight;
}
// Chromium's `[pid:tid:date/time:LEVEL:CONSOLE(n)] "text", source: url (line)`
// shown as time, text and where it came from.
function formatConsole(text) {
  return text.replace(/^\[\d+:\d+:\d{4}\/(\d\d)(\d\d)(\d\d)\.\d+:\w+:CONSOLE\(\d+\)\] "([\s\S]*?)", source: (.*) \((\d+)\)$/gm,
    (_, h, m, s, message, source, line) => {
      const short = source.startsWith('data:') ? 'data:' : source.length > 60 ? '…' + source.slice(-59) : source;
      return `${h}:${m}:${s}  ${message}` + (short ? `  (${short}:${line})` : '');
    });
}
let consoleEnabled = false;
let consoleTimer;
function showConsoleControls(state) {
  const available = Boolean(state?.available);
  consoleEnabled = available && state.enabled;
  $('consoleToggle').hidden = $('consoleNote').hidden = !available;
  $('consoleToggle').textContent = t(consoleEnabled ? 'Desactivar captura' : 'Activar captura');
}
// `quiet` is the automatic refresh of the browser console: no placeholder and
// no jump away from what the user is reading.
async function logs(e, quiet = false) {
  e?.preventDefault();
  clearTimeout(consoleTimer);
  logRequest?.abort();
  const controller = new AbortController();
  logRequest = controller;
  const timer = setTimeout(() => controller.abort(), 10000);
  const output = $('logs');
  const path = $('path').value;
  const filter = $('grep').value;
  const follow = !quiet || output.scrollHeight - output.scrollTop - output.clientHeight < 40;
  if (!quiet) {
    output.textContent = t('Leyendo…');
    logPlaceholder = true;
    showConsoleControls();
  }
  const params = new URLSearchParams({path, lines:150, grep:filter});
  try {
    let unavailable = '';
    if (path === 'browser') {
      const state = await request('browser-console', {signal:controller.signal});
      showConsoleControls(state);
      if (!state.available) unavailable = t('La consola no está disponible en este equipo. ') + state.error;
    }
    const data = unavailable ? {lines:[]} : await request('logs?' + params, {signal:controller.signal});
    let empty = filter ? 'No hay líneas para este filtro.' : '';
    if (!empty && path === 'activity') empty = 'Sin actividad registrada todavía.';
    if (!empty && path === 'browser') {
      empty = consoleEnabled ? 'Sin mensajes todavía. Abre una página en el navegador del Kindle.' : 'La captura está desactivada.';
    }
    let text = data.lines.length ? data.lines.join('\n') : unavailable || t(empty || 'No hay líneas para este filtro.');
    if (path === 'browser') text = formatConsole(text);
    logPlaceholder = !data.lines.length;
    if (output.textContent !== text) {
      output.textContent = text;
      if (follow) output.scrollTop = output.scrollHeight;
    }
  } catch (error) {
    if (controller === logRequest) {
      output.textContent = t('No se pudo leer el registro. ') + error.message;
      logPlaceholder = true;
    }
  } finally { clearTimeout(timer); }
  if (controller === logRequest && path === 'browser' && consoleEnabled) scheduleConsole();
}
function scheduleConsole() {
  consoleTimer = setTimeout(() => {
    if (!$('logPanel').open || $('path').value !== 'browser') return;
    if (document.hidden) scheduleConsole();
    else logs(null, true);
  }, 2000);
}
async function toggleConsole() {
  clearTimeout(consoleTimer);
  logRequest?.abort();
  $('consoleToggle').disabled = true;
  try {
    await request('browser-console', {body:{enabled:!consoleEnabled}});
    await logs();
  } catch (error) {
    $('logs').textContent = t('No se pudo cambiar la captura. ') + error.message;
    logPlaceholder = true;
  } finally { $('consoleToggle').disabled = false; }
}
$('consoleToggle').onclick = toggleConsole;

$('logForm').onsubmit = $('path').onchange = logs;
$('logPanel').ontoggle = () => {
  if (!$('logPanel').open) {
    clearTimeout(consoleTimer);
    logRequest?.abort();
    return;
  }
  if (!$('warning').hidden) $('path').value = '/var/log/Xorg.0.log.old';
  logs();
};
// Format complete Kindle codes only on submit. A custom token can have the
// same shape as a code, so the dialog also offers literal entry.
function formatAccessCode(value) {
  const trimmed = value.trim();
  const code = /^([A-HJ-NP-Z2-9]{4})-?([A-HJ-NP-Z2-9]{4})$/i.exec(trimmed);
  return code ? (code[1] + '-' + code[2]).toUpperCase() : trimmed;
}

$('auth').oncancel = e => { if (!token) e.preventDefault(); };

$('toggleToken').onclick = () => {
  const input = $('token');
  const hide = input.type === 'text';
  input.type = hide ? 'password' : 'text';
  $('eyeIcon').setAttribute('href', hide ? '#eye-off' : '#eye');
  $('toggleToken').setAttribute('aria-pressed', String(hide));
  $('toggleToken').setAttribute('aria-label', hide ? t('Mostrar código') : t('Ocultar código'));
  input.focus();
};

$('authForm').onsubmit = e => {
  e.preventDefault();
  const value = $('token').value;
  token = $('literalToken').checked ? value : formatAccessCode(value);
  storageSet(TOKEN_STORAGE_KEY, token);
  $('authError').textContent = '';
  $('auth').close();
  resume();
};
$('reloadInfo').onclick = loadInfo;
$('reload').onclick = () => { refresh(); loadInfo(); if (!stream) connect(); };
const scale = storageGet('ksc.scale');
if (['.5', '.75', '1'].includes(scale)) $('scale').value = scale;
$('scale').onchange = () => {
  storageSet('ksc.scale', $('scale').value);
  refresh();
};
function setPaper(enabled) {
  $('glass').classList.toggle('paper', enabled);
  $('paper').setAttribute('aria-pressed', String(enabled));
}
setPaper(storageGet(PAPER_STORAGE_KEY, 'on') !== 'off');
$('paper').onclick = () => {
  const enabled = !$('glass').classList.contains('paper');
  setPaper(enabled);
  storageSet(PAPER_STORAGE_KEY, enabled ? 'on' : 'off');
};
live.checked = storageGet('ksc.live', 'on') !== 'off';
live.onchange = () => {
  storageSet('ksc.live', live.checked ? 'on' : 'off');
  connect();
  if (!live.checked && !frame) { loadInfo(); refresh(); }
};
$('focus').onclick = () => {
  const expanded = document.body.classList.toggle('focus');
  storageSet('ksc.focus', expanded ? 'on' : '');
  $('focus').setAttribute('aria-pressed', expanded);
  $('focus').title = expanded ? t('Mostrar controles') : t('Ampliar visor');
  $('focus').setAttribute('aria-label', $('focus').title);
};
document.addEventListener('keydown', e => {
  if (e.key === 'Escape' && document.body.classList.contains('focus') && !document.querySelector('dialog[open]')) $('focus').click();
});
const splitter = $('splitter');
const workspace = $('workspace');
const stage = $('stage');
const panelWidth = Number(storageGet('ksc.panelWidth'));
if (Number.isFinite(panelWidth) && panelWidth >= 350) {
  workspace.style.setProperty('--panel-width', panelWidth + 'px');
}
function resizeViewer(width) {
  const panel = Math.max(350, Math.min(workspace.clientWidth - 436, workspace.clientWidth - width));
  workspace.style.setProperty('--panel-width', panel + 'px');
}
function resetViewer() {
  storageSet('ksc.panelWidth', '');
  workspace.style.removeProperty('--panel-width');
}
let dragOffset = 0;
splitter.onpointerdown = e => {
  if (!e.isPrimary || e.button !== 0) return;
  dragOffset = e.clientX - stage.offsetWidth;
  splitter.setPointerCapture(e.pointerId);
};
splitter.onpointermove = e => {
  if (splitter.hasPointerCapture(e.pointerId)) resizeViewer(e.clientX - dragOffset);
};
function savePanelWidth() {
  storageSet('ksc.panelWidth', workspace.style.getPropertyValue('--panel-width').replace('px', ''));
}
splitter.onlostpointercapture = savePanelWidth;
splitter.ondblclick = resetViewer;
splitter.onkeydown = e => {
  if (e.key === 'ArrowLeft') resizeViewer(stage.offsetWidth - 20);
  else if (e.key === 'ArrowRight') resizeViewer(stage.offsetWidth + 20);
  else if (e.key === 'Home') resizeViewer(0);
  else if (e.key === 'End') resizeViewer(workspace.clientWidth);
  else if (e.key === 'Enter') resetViewer();
  else return;
  savePanelWidth();
  e.preventDefault();
};
if (typeof ResizeObserver !== 'undefined') {
  new ResizeObserver(() => {
    if (splitter.offsetWidth) {
      splitter.setAttribute('aria-valuenow', Math.round(100 * stage.offsetWidth / workspace.clientWidth));
    }
  }).observe(stage);
}

function resume() {
  if (live.checked) connect();
  else { loadInfo(); refresh(); }
}
document.addEventListener('visibilitychange', () => {
  cancelPointer();
  if (document.hidden) stopStream();
  else if (live.checked) connect();
});
window.addEventListener('online', resume);
window.addEventListener('pagehide', stopStream);
window.addEventListener('pageshow', e => { if (e.persisted) resume(); });
setInterval(() => { if (!document.hidden && live.checked && online) loadInfo(); }, INFO_POLL_MS);
// Darken light accents until white button text has at least 4.5:1 contrast.
function readableAccent(hex) {
  const rgb = hex.slice(1).match(/../g).map(pair => parseInt(pair, 16));
  const linear = n => n <= 10 ? n / 3294.6 : ((n / 255 + .055) / 1.055) ** 2.4;
  while (.2126 * linear(rgb[0]) + .7152 * linear(rgb[1]) + .0722 * linear(rgb[2]) > .1833) {
    for (let i = 0; i < 3; i++) rgb[i] = Math.floor(rgb[i] * .98);
  }
  return '#' + rgb.map(n => n.toString(16).padStart(2, '0')).join('');
}

const accentMode = $('accentMode');
const accentColor = $('accentColor');
const savedMode = storageGet('ksc.accentMode');
accentMode.value = ['sync', 'custom'].includes(savedMode) ? savedMode : 'original';
const savedAccent = storageGet('ksc.accent');
accentColor.value = /^#[0-9a-f]{6}$/i.test(savedAccent) ? savedAccent : '#484fd3';
function applyAccent() {
  const mode = accentMode.value;
  $('accentEntry').hidden = mode !== 'custom';
  $('accentHex').value = accentColor.value.toUpperCase();
  const source = mode === 'sync' ? $('customColor').value : accentColor.value;
  const style = document.documentElement.style;
  const colors = {
    '--accent': readableAccent(source),
    '--stage-dot': 'color-mix(in srgb, var(--accent) 19%, transparent)',
    '--stage-light': 'color-mix(in srgb, var(--accent) 2%, white)',
    '--stage-mid': 'color-mix(in srgb, var(--accent) 9%, white)',
    '--stage-edge': 'color-mix(in srgb, var(--accent) 15%, white)',
    '--accent-hover': 'color-mix(in srgb, var(--accent) 87%, black)',
    '--accent-active': 'color-mix(in srgb, var(--accent) 72%, black)',
    '--accent-border': 'color-mix(in srgb, var(--accent) 40%, white)',
    '--accent-tint-hover': 'color-mix(in srgb, var(--accent) 15%, white)',
    '--tint': 'color-mix(in srgb, var(--accent) 9%, white)'
  };
  for (const [key, value] of Object.entries(colors)) {
    if (mode === 'original') style.removeProperty(key);
    else style.setProperty(key, value);
  }
}
accentMode.onchange = () => {
  storageSet('ksc.accentMode', accentMode.value);
  applyAccent();
};
accentColor.oninput = () => {
  storageSet('ksc.accent', accentColor.value);
  applyAccent();
};
$('accentHex').oninput = e => {
  const hex = e.target.value.replace(/^#/, '');
  if (/^[0-9a-f]{6}$/i.test(hex)) {
    accentColor.value = '#' + hex;
    accentColor.oninput();
  }
};
$('accentHex').onblur = () => { $('accentHex').value = accentColor.value.toUpperCase(); };

const swatches = document.querySelectorAll('#palette button');
const channels = [...document.querySelectorAll('#rgb input[type=number]')];
const ranges = [...document.querySelectorAll('#rgb input[type=range]')];
const ORIGINAL_CASE = PAPERWHITES[12].color;
let edgeOnly = storageGet('ksc.coverage') !== 'full';
function syncChannels() {
  const values = $('customColor').value.slice(1).match(/../g);
  channels.forEach((input, i) => {
    const range = ranges[i];
    const endpoint = hex => '#' + values.map((v, j) => i === j ? hex : v).join('');
    range.style.setProperty('--low', endpoint('00'));
    range.style.setProperty('--high', endpoint('ff'));
    range.value = parseInt(values[i], 16);
    if (document.activeElement !== input || !input.validity.valid) input.value = range.value;
  });
}
function setCaseColor(value) {
  const color = /^#[0-9a-f]{6}$/i.test(value) ? value.toLowerCase() : PAPERWHITES[activeModel() || '12'].color;
  const reader = $('reader');
  reader.classList.toggle('tinted', !edgeOnly || color !== ORIGINAL_CASE);
  reader.classList.toggle('edge-only', edgeOnly);
  $('edgeOnly').setAttribute('aria-pressed', String(edgeOnly));
  $('fullCase').setAttribute('aria-pressed', String(!edgeOnly));
  reader.style.setProperty('--case', color);
  if (color) {
    const [r, g, b] = color.slice(1).match(/../g).map(hex => parseInt(hex, 16));
    const mark = r * .299 + g * .587 + b * .114 > 150 ? '#0007' : '#fff6';
    reader.style.setProperty('--mark', mark);
    $('design').style.setProperty('--mark', edgeOnly ? '#888' : mark);
  }
  $('customColor').value = color;
  $('hexColor').value = $('customColor').value.toUpperCase();
  syncChannels();
  for (const button of swatches) {
    button.setAttribute('aria-pressed', String(button.dataset.color === color));
  }
  storageSet('ksc.case', /^#[0-9a-f]{6}$/i.test(value) ? color : '');
  applyAccent();
}
for (const button of swatches) {
  button.style.setProperty('--swatch', button.dataset.color);
  button.onclick = () => setCaseColor(button.dataset.color);
}
ranges.forEach((range, i) => {
  range.oninput = () => {
    channels[i].value = range.value;
    channels[i].oninput();
  };
});
for (const channel of channels) {
  channel.oninput = () => {
    if (channels.every(input => input.validity.valid)) {
      setCaseColor('#' + channels.map(input => input.valueAsNumber.toString(16).padStart(2, '0')).join(''));
    }
  };
  channel.onblur = syncChannels;
}
$('customColor').oninput = e => setCaseColor(e.target.value);
$('hexColor').oninput = e => {
  const hex = e.target.value.replace(/^#/, '');
  if (/^[0-9a-f]{6}$/i.test(hex)) setCaseColor('#' + hex);
};
$('hexColor').onblur = () => { $('hexColor').value = $('customColor').value.toUpperCase(); };
function setCoverage(edge, color) {
  edgeOnly = edge;
  storageSet('ksc.coverage', edge ? 'edge' : 'full');
  setCaseColor(color);
}
$('edgeOnly').onclick = () => setCoverage(true, $('customColor').value);
$('fullCase').onclick = () => setCoverage(false, $('customColor').value);
$('resetSettings').onclick = () => {
  accentMode.value = 'original';
  accentColor.value = '#484fd3';
  storageSet('ksc.accentMode', '');
  storageSet('ksc.accent', '');
  modelOverride.value = 'auto';
  modelOverride.onchange();
  setCoverage(true, '');
  storageSet(LANGUAGE_KEY, '');
  language = browserLanguage;
  applyLanguage();
};
$('settings').onclick = () => $('design').showModal();
$('closeDesign').onclick = $('doneDesign').onclick = () => $('design').close();
setCaseColor(storageGet('ksc.case'));
updateModel();

for (const panel of document.querySelectorAll('aside details')) {
  const key = 'ksc.' + panel.id;
  panel.open = storageGet(key, panel.open ? 'on' : 'off') === 'on';
  panel.addEventListener('toggle', () => storageSet(key, panel.open ? 'on' : 'off'));
}
if (storageGet('ksc.focus') === 'on') $('focus').click();
bindMarkup(document.body);
for (const select of document.querySelectorAll('.language')) {
  select.onchange = () => changeLanguage(select.value);
}
applyLanguage();
resume();

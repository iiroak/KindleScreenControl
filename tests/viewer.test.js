// SPDX-License-Identifier: GPL-3.0-only
// See NOTICE for the attribution requirement under GPLv3 section 7(b).
'use strict';
const assert = require('node:assert/strict');
const {readFileSync} = require('node:fs');
const {join} = require('node:path');
const {test} = require('node:test');
const vm = require('node:vm');

function viewer(opts = {}) {
  const requests = [], draws = [], elements = new Map();
  const storage = opts.storage || new Map();
  const replaced = [];
  let timer;
  const noop = () => {};
  const element = id => {
    if (!elements.has(id)) elements.set(id, {
      dataset:{}, classList:{toggle:noop}, style:{setProperty:noop}, setAttribute:noop,
      value:'', open:false, select:noop,
      showModal() { this.open = true; },
      close() { this.open = false; },
      getContext:() => ({drawImage:(_, x, y) => draws.push([x, y])})
    });
    return elements.get(id);
  };
  element('auto').checked = true;
  element('scale').value = '1';
  const localStorage = {
    getItem: k => (storage.has(k) ? storage.get(k) : null),
    setItem: (k, v) => storage.set(k, String(v)),
    removeItem: k => storage.delete(k),
  };
  const document = {hidden:true, documentElement:{style:{setProperty:noop, removeProperty:noop}},
    body:{classList:{contains:() => false}, querySelectorAll:() => []},
    createTreeWalker:() => ({nextNode:() => false}), querySelectorAll:() => [], addEventListener:noop, getElementById:element};
  const context = vm.createContext({
    document, NodeFilter:{SHOW_TEXT:4}, navigator:{language:opts.language}, window:{addEventListener:noop},
    location:{search:opts.search || '', pathname:'/'},
    history:{replaceState:(_, __, url) => replaced.push(url)},
    localStorage,
    URLSearchParams, AbortSignal, AbortController, setInterval:noop, clearTimeout:noop,
    setTimeout(fn, ms) { if (ms === 320) timer = fn; },
    createImageBitmap: async blob => ({width:blob.size, height:blob.size, close:noop}),
    async fetch(url, options) {
      if (url === '/api/tap') return Response.json({ok:true, changed:true, hash:'b'});
      return new Promise(resolve => requests.push({
        url,
        tag:options.headers['If-None-Match'],
        auth:options.headers.Authorization,
        client:options.headers['X-Ksc-Client'],
        resolve,
      }));
    }
  });
  vm.runInContext(readFileSync(join(__dirname, '../src/web/app.js'), 'utf8'), context);
  document.hidden = false;
  function respond(index, hash, base, status = 200) {
    const headers = {'X-Frame-Hash':hash, ETag:'"' + hash + '"', 'X-Screen-Width':'8', 'X-Screen-Height':'8'};
    if (base) headers['X-Frame-Base'] = base;
    if (base && status === 200) headers['X-Frame-Rect'] = '2,4,1,1';
    requests[index].resolve(new Response(status === 200 ? new Uint8Array(base ? 1 : 8) : null,
      {headers, status}));
  }
  return {context, requests, draws, respond, fire:() => timer(), element, storage, replaced};
}

test('page buttons appear only when the reader reports them', () => {
  const {context, element} = viewer();
  assert.equal(element('pageKeys').hidden, true);
  vm.runInContext("info = {input:{supported_keys:['power','pageup','pagedown']}}; updateControls()", context);
  assert.equal(element('pageKeys').hidden, false);
  vm.runInContext("info.input.supported_keys = ['power']; updateControls()", context);
  assert.equal(element('pageKeys').hidden, true);
});

test('gesture fallback and repeated notifications share an in-flight image', async () => {
  const {context, requests, draws, respond, fire} = viewer();
  const initial = context.refresh('a');
  respond(0, 'a');
  await initial;
  await context.send('tap', {});
  const next = context.refresh('b');
  fire();
  context.refresh('b');
  respond(1, 'b', 'a');
  await next;
  assert.deepEqual(draws, [[0,0], [2,4]]);
  assert.deepEqual(requests.map(r => r.tag), [undefined, '"a"']);
});

test('an already drawn update cancels the delayed gesture request', async () => {
  const {context, requests, respond, fire} = viewer();
  const initial = context.refresh('a');
  respond(0, 'a');
  await initial;
  await context.send('tap', {});
  const next = context.refresh('b');
  respond(1, 'b', 'a');
  await next;
  fire();
  assert.equal(requests.length, 2);
});

test('advance on 204, keep pixels on 304, recover a mismatched base and reset on scale change', async () => {
  const {context, requests, respond, draws, element} = viewer();
  const initial = context.refresh('a');
  respond(0, 'a');
  await initial;
  const invisible = context.refresh('b');
  respond(1, 'b', 'a', 204);
  await invisible;
  const unchanged = context.refresh();
  assert.equal(requests[2].tag, '"b"');
  respond(2, 'b', null, 304);
  await unchanged;
  assert.deepEqual(draws, [[0,0]]);
  const mismatch = context.refresh('c');
  respond(3, 'c', 'a');
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(requests[4].tag, undefined);
  respond(4, 'c');
  await mismatch;
  assert.deepEqual(draws, [[0,0], [0,0]]);
  element('scale').value = '.5';
  const resized = context.refresh('c');
  assert.equal(requests[5].tag, undefined);
  respond(5, 'c');
  await resized;
});

test('auth token persists across reloads, from URL, and clears on 401', async () => {
  const storage = new Map();
  const first = viewer({storage});
  first.element('token').value = 'abcdwxyz';
  first.element('auth').open = true;
  first.element('authForm').onsubmit({preventDefault() {}});
  assert.equal(storage.get('ksc.token'), 'ABCD-WXYZ');
  assert.equal(first.element('auth').open, false);

  // Simulated reload reads persisted token and sends Authorization header.
  const reloaded = viewer({storage});
  const req = reloaded.context.request('info');
  assert.equal(reloaded.requests[0].auth, 'Bearer ABCD-WXYZ');
  assert.equal(reloaded.element('auth').open, false);
  reloaded.requests[0].resolve(Response.json({ok:true}));
  await req;

  // 401 clears stale stored token and opens auth dialog.
  const failing = reloaded.context.request('info');
  reloaded.requests[1].resolve(new Response(null, {status:401}));
  await assert.rejects(failing, /token/i);
  assert.equal(storage.has('ksc.token'), false);
  assert.equal(reloaded.element('auth').open, true);

  // URL token persists and strips query string via history.replaceState.
  const fromUrl = viewer({storage, search:'?token=ABCD-WXYZ'});
  assert.equal(storage.get('ksc.token'), 'ABCD-WXYZ');
  assert.deepEqual(fromUrl.replaced, ['/']);
});

test('custom tokens keep case and punctuation when typed or pasted', () => {
  for (const [value, literal] of [['Ab-c', false], ['abcDefghijk', false], ['abcdwxyz', true], ['abcd-Wxyz', true]]) {
    for (const paste of [true, false]) {
      const {element, requests} = viewer();
      element('literalToken').checked = literal;
      const input = element('token');
      for (const part of paste ? [value] : value) {
        input.value += part;
        input.oninput?.({target:input});
      }
      assert.equal(input.value, value);
      element('authForm').onsubmit({preventDefault() {}});
      assert.equal(requests[0].auth, 'Bearer ' + value);
    }
  }
});

test('language follows the browser until changed and updates existing status and metrics', () => {
  const {context, element, storage} = viewer({language:'en-US'});
  assert.equal(context.document.documentElement.lang, 'en');
  assert.equal(element('status').textContent, 'Connecting');
  context.status('Conectado', 'ok');
  context.renderMetrics({cpu_percent:12.5, memory:{total_kb:2048, used_kb:1024}});
  assert.equal(element('cpuValue').textContent, '12.5%');
  assert.equal(element('ramSize').textContent, '1 of 2 MiB · ');
  context.changeLanguage('es');
  assert.equal(element('status').textContent, 'Conectado');
  assert.equal(element('cpuValue').textContent, '12,5 %');
  assert.equal(element('ramSize').textContent, '1 de 2 MiB · ');
  assert.equal(context.batteryStatus('Discharging'), 'Descargando');
  assert.equal(storage.get('ksc.language'), 'es');
  assert.equal(viewer({storage, language:'en-GB'}).context.document.documentElement.lang, 'es');
  context.changeLanguage('en');
  assert.equal(element('status').textContent, 'Connected');
  assert.equal(viewer({storage, language:'es-CL'}).context.document.documentElement.lang, 'en');
});

test('unsupported languages fall back to Spanish and access errors follow the selection', async () => {
  const {context, element, requests} = viewer({language:'fr', storage:new Map([['ksc.language','xx'],['ksc.token','test']])});
  assert.equal(context.document.documentElement.lang, 'es');
  const pending = context.request('info');
  requests[0].resolve(new Response(null, {status:401}));
  await assert.rejects(pending, /token/);
  assert.match(element('authError').textContent, /Código incorrecto/);
  context.changeLanguage('en');
  assert.equal(element('status').textContent, 'Access restricted');
  assert.match(element('authError').textContent, /Incorrect code/);
});

test('viewer restores preferences and ignores invalid case colors', () => {
  const storage = new Map([['ksc.case', 'invalid']]);
  const {element} = viewer({storage});
  assert.equal(element('customColor').value, '#21877f');
  element('customColor').oninput({target:{value:'#abcdef'}});
  element('scale').value = '.75';
  element('scale').onchange();
  element('auto').checked = false;
  element('auto').onchange();
  const restored = viewer({storage}).element;
  assert.equal(restored('customColor').value, '#abcdef');
  assert.equal(restored('scale').value, '.75');
  assert.equal(restored('auto').checked, false);
});

test('accent can follow the case or stay independent across reloads', () => {
  const {element, context, storage} = viewer();
  const properties = new Map();
  const style = context.document.documentElement.style;
  style.setProperty = (name, value) => properties.set(name, value);
  style.removeProperty = name => properties.delete(name);
  const mode = element('accentMode');
  mode.value = 'sync';
  mode.onchange();
  element('customColor').oninput({target:{value:'#123456'}});
  assert.equal(properties.get('--accent'), '#123456');
  element('edgeOnly').onclick();
  assert.equal(storage.get('ksc.coverage'), 'edge');
  element('customColor').oninput({target:{value:'#ffffff'}});
  const light = properties.get('--accent');
  assert.ok(parseInt(light.slice(1, 3), 16) <= 118);
  assert.equal(element('customColor').value, '#ffffff');
  mode.value = 'custom';
  mode.onchange();
  element('accentHex').oninput({target:{value:'008844'}});
  element('customColor').oninput({target:{value:'#202020'}});
  assert.equal(properties.get('--accent'), '#008844');
  const restored = viewer({storage}).element;
  assert.equal(restored('accentMode').value, 'custom');
  assert.equal(restored('accentColor').value, '#008844');
  assert.equal(restored('customColor').value, '#202020');
  mode.value = 'original';
  mode.onchange();
  assert.equal(properties.has('--accent'), false);
});

test('reset settings restores modal defaults without changing access or viewer preferences', () => {
  const storage = new Map([['ksc.token','test'], ['ksc.language','en'], ['ksc.accentMode','custom'],
    ['ksc.accent','#123456'], ['ksc.case','#ff0000'], ['ksc.coverage','full'], ['ksc.scale','.75']]);
  viewer({storage, language:'es-CL'}).element('resetSettings').onclick();
  const {element, context} = viewer({storage, language:'es-CL'});
  assert.equal(context.document.documentElement.lang, 'es');
  assert.equal(element('accentMode').value, 'original');
  assert.equal(element('customColor').value, '#21877f');
  assert.equal(storage.get('ksc.coverage'), 'edge');
  assert.equal(storage.get('ksc.token'), 'test');
  assert.equal(element('scale').value, '.75');
});

test('requests identify web client and live activity appends with grep and placeholder handling', async () => {
  const {context, requests, element} = viewer();
  const pending = context.request('info');
  assert.equal(requests[0].client, 'web');
  requests[0].resolve(Response.json({ok:true}));
  await pending;

  element('logPanel').open = true;
  element('path').value = 'activity';
  const load = context.logs();
  requests[1].resolve(Response.json({ok:true, path:'activity', count:0, lines:[], seq:0}));
  await load;
  assert.match(element('logs').textContent, /Sin actividad/);

  // Ignored when grep does not match.
  element('grep').value = 'tap';
  context.appendActivity({line:'[10:00:00.000] [cli] info -> ok (3ms)'});
  assert.match(element('logs').textContent, /Sin actividad/);

  // Matching entry replaces placeholder and subsequent matching entries append.
  context.appendActivity({line:'[10:00:01.000] [cli] tap (10,20) 55ms -> ok (80ms)'});
  assert.equal(element('logs').textContent, '[10:00:01.000] [cli] tap (10,20) 55ms -> ok (80ms)');
  context.appendActivity({line:'[10:00:02.000] [cli] tap (30,40) 55ms -> ok (70ms)'});
  assert.equal(
    element('logs').textContent,
    '[10:00:01.000] [cli] tap (10,20) 55ms -> ok (80ms)\n[10:00:02.000] [cli] tap (30,40) 55ms -> ok (70ms)'
  );

  // Ignored when another log file is selected.
  element('path').value = '/var/log/messages';
  context.appendActivity({line:'[10:00:03.000] [cli] tap (50,60) 55ms -> ok (60ms)'});
  assert.equal(element('logs').textContent.split('\n').length, 2);
});

test('browser console source shows its switch and reads the log', async () => {
  const {context, requests, element} = viewer({language:'en'});
  const tick = () => new Promise(resolve => setImmediate(resolve));
  element('logPanel').open = true;
  element('path').value = 'browser';
  const load = context.logs();
  assert.equal(requests[0].url, '/api/browser-console');
  requests[0].resolve(Response.json({ok:true, available:true, enabled:false, path:'/tmp/ksc-browser.log'}));
  await tick();
  assert.match(requests[1].url, /^\/api\/logs\?path=browser&/);
  requests[1].resolve(Response.json({ok:true, lines:[]}));
  await load;
  assert.equal(element('consoleToggle').hidden, false);
  assert.equal(element('consoleToggle').textContent, 'Start capture');
  assert.equal(element('logs').textContent, 'Capture is off.');

  assert.equal(context.formatConsole([
    '[1:1:1226/155323.6:INFO:CONSOLE(1)] "two', 'lines", source: http://example/app.js (12)',
    '[1:1:1226/155324.0:INFO:CONSOLE(1)] "inline", source: data:text/html,<p> x (1)',
  ].join('\n')), '15:53:23  two\nlines  (http://example/app.js:12)\n15:53:24  inline  (data::1)');

  element('path').value = '/var/log/messages';
  context.logs();
  assert.equal(element('consoleToggle').hidden, true);
});

test('Paperwhite profiles match native and rotated resolutions and persist overrides', () => {
  const {context, element, storage} = viewer();
  for (const [model, w, h] of [['10',1072,1448], ['11',1236,1648], ['12',1272,1696]]) {
    assert.equal(context.detectPaperwhite(w, h), model);
    assert.equal(context.detectPaperwhite(h, w), model);
    element('modelOverride').value = model;
    element('modelOverride').onchange();
    assert.equal(viewer({storage}).element('reader').dataset.model, model);
  }
  assert.equal(context.detectPaperwhite(600, 800), undefined);
  element('resetSettings').onclick();
  assert.equal(storage.has('ksc.model'), false);
});

test('the case turns with rotated and natively landscape captures', () => {
  const {context, element} = viewer();
  const props = {};
  element('reader').style.setProperty = (name, value) => { props[name] = value; };
  const show = (fb, width, height) => {
    context.fixture = {fb, frame:width && {width, height, scale:1}};
    vm.runInContext('info = {fb:fixture.fb}; frame = fixture.frame; updateModel()', context);
    const inset = props['--glass-inset'].split(' ').map(parseFloat);
    // The widest bezel carries the logo: 0 top, 1 right, 2 bottom, 3 left.
    return [props['--turn'], inset.indexOf(Math.max(...inset)), props['--ratio'] > 1];
  };
  const native = rotate => ({width:1236, height:1648, rotate});
  assert.deepEqual(show(native(0), 1236, 1648), ['0deg', 2, false]);
  assert.deepEqual(show(native(90), 1648, 1236), ['90deg', 3, true]);
  assert.deepEqual(show(native(180), 1236, 1648), ['180deg', 0, false]);
  assert.deepEqual(show(native(270), 1648, 1236), ['270deg', 1, true]);
  assert.deepEqual(show({width:1648, height:1236, rotate:0}, 1648, 1236), ['270deg', 1, true]);
  // A frame can arrive before the info that explains its shape.
  assert.deepEqual(show(native(0), 1648, 1236), ['270deg', 1, true]);
  assert.deepEqual(show(undefined, 1236, 1648), ['0deg', 2, false]);
});

test('storage shows used and available space and accepts older servers', () => {
  const {context, element} = viewer({language:'en'});
  context.renderStorage({total_bytes:13600000000, used_bytes:5100000000, available_bytes:8500000000});
  assert.equal(element('storageUsage').textContent, '5.1 of 13.6 GB · 37.5%');
  assert.equal(element('storageFree').textContent, '8.5 GB');
  context.renderStorage();
  assert.equal(element('storageUsage').textContent, 'Unavailable');
  assert.equal(element('storageFree').textContent, 'Unavailable');
});

import './viewer.css';
import { createCatalog } from './catalog.js';
import { soundSamples } from './formats.js';

const $ = selector => document.querySelector(selector);
const categories = ['All', 'Sprites', 'Tiles', 'Pictures', 'Font', 'Maps', 'Sounds', 'Text', 'Data', 'Files'];
let files = new Map(), catalog = { assets: [], errors: [], graphics: null };
let category = 'All', limit = 96, scale = 2, audioContext, audioSource, gain, animationTimer;
let importVersion = 0, detailAsset = null;
const bitmapCache = new WeakMap();
function element(tag, className, text) {
  const node = document.createElement(tag);
  if (className) node.className = className;
  if (text !== undefined) node.textContent = text;
  return node;
}
function button(label, action, className = '') {
  const node = element('button', className, label); node.addEventListener('click', action); return node;
}
function status(message) { $('#status').textContent = message; }
function pixelCanvas(asset) {
  let original = bitmapCache.get(asset);
  if (!original) {
    original = element('canvas'); original.width = asset.width; original.height = asset.height;
    original.getContext('2d').putImageData(new ImageData(asset.rgba, asset.width, asset.height), 0, 0);
    bitmapCache.set(asset, original);
  }
  const canvas = element('canvas'); canvas.width = original.width; canvas.height = original.height;
  canvas.getContext('2d').drawImage(original, 0, 0);
  canvas.setAttribute('aria-label', asset.name); canvas.setAttribute('role', 'img');
  return canvas;
}
function drawMap(asset, objects = false) {
  const canvas = element('canvas'); canvas.width = asset.width * 16; canvas.height = asset.height * 16;
  const ctx = canvas.getContext('2d');
  const tiles = catalog.graphics?.tiles;
  ctx.fillStyle = '#192332'; ctx.fillRect(0, 0, canvas.width, canvas.height);
  for (let i = 0; i < asset.tiles.length; i++) {
    const x = i % asset.width * 16, y = Math.floor(i / asset.width) * 16;
    const tile = tiles?.[asset.tiles[i]];
    if (tile) {
      if (!bitmapCache.has(tile)) pixelCanvas(tile);
      ctx.drawImage(bitmapCache.get(tile), x, y);
    } else {
      ctx.fillStyle = asset.tiles[i] % 2 ? '#543c66' : '#302a47'; ctx.fillRect(x, y, 16, 16);
    }
    if (objects && asset.objects[i]) {
      ctx.fillStyle = '#f2bf63cc'; ctx.fillRect(x, y, 16, 16);
      ctx.fillStyle = '#171723'; ctx.font = '7px monospace'; ctx.fillText(String(asset.objects[i]), x + 1, y + 10);
    }
  }
  canvas.setAttribute('aria-label', `${asset.name} map`); canvas.setAttribute('role', 'img');
  return canvas;
}
function waveform(asset) {
  const canvas = element('canvas', 'waveform'); canvas.width = 320; canvas.height = 96;
  const ctx = canvas.getContext('2d'); ctx.strokeStyle = '#91c5b2'; ctx.lineWidth = 1.5;
  ctx.beginPath();
  for (let x = 0; x < 320; x++) {
    const d = asset.divisors[Math.min(asset.divisors.length - 1, Math.floor(x / 320 * asset.divisors.length))];
    const height = d ? Math.min(39, Math.max(3, (Math.log2(1193181 / d) - 5) * 5)) : 1;
    ctx.moveTo(x, 48 - height); ctx.lineTo(x, 48 + height);
  }
  ctx.stroke(); return canvas;
}
function stopAudio() {
  if (audioSource) { audioSource.onended = null; audioSource.stop(); audioSource = null; }
  document.querySelectorAll('.playing').forEach(node => node.classList.remove('playing'));
  document.querySelectorAll('[data-audio-state]').forEach(node => node.textContent = 'Play sound');
}
async function playSound(asset, target) {
  try {
    stopAudio();
    audioContext ||= new AudioContext(); await audioContext.resume();
    const samples = soundSamples(asset, audioContext.sampleRate);
    if (!samples.length) return;
    const buffer = audioContext.createBuffer(1, samples.length, audioContext.sampleRate);
    buffer.copyToChannel(samples, 0);
    if (!gain) { gain = audioContext.createGain(); gain.connect(audioContext.destination); }
    gain.gain.value = Number($('#volume')?.value ?? 0.6);
    const source = audioContext.createBufferSource(); source.buffer = buffer; source.connect(gain);
    audioSource = source;
    target?.classList.add('playing');
    if (target?.hasAttribute('data-audio-state')) target.textContent = 'Playing…';
    source.onended = () => { if (audioSource === source) { audioSource = null; target?.classList.remove('playing'); if (target?.hasAttribute('data-audio-state')) target.textContent = 'Play sound'; } };
    source.start();
  } catch (error) { status(`Audio could not start: ${error.message}`); }
}
function saveBlob(blob, filename) {
  const url = URL.createObjectURL(blob), link = element('a'); link.href = url; link.download = filename;
  document.body.append(link); link.click(); link.remove();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
}
function exportPNG(canvas, name) { canvas.toBlob(blob => { if (blob) saveBlob(blob, `${name}.png`); }); }
function exportWAV(asset) {
  const samples = soundSamples(asset), bytes = new ArrayBuffer(44 + samples.length * 2), v = new DataView(bytes);
  const tag = (offset, value) => [...value].forEach((c, i) => v.setUint8(offset + i, c.charCodeAt(0)));
  tag(0, 'RIFF'); v.setUint32(4, bytes.byteLength - 8, true); tag(8, 'WAVE'); tag(12, 'fmt ');
  v.setUint32(16, 16, true); v.setUint16(20, 1, true); v.setUint16(22, 1, true);
  v.setUint32(24, 44100, true); v.setUint32(28, 88200, true); v.setUint16(32, 2, true); v.setUint16(34, 16, true);
  tag(36, 'data'); v.setUint32(40, samples.length * 2, true);
  samples.forEach((sample, i) => v.setInt16(44 + i * 2, Math.round(sample * 32767), true));
  saveBlob(new Blob([bytes], { type: 'audio/wav' }), `${asset.name}-${asset.id}.wav`);
}
function renderNavigation() {
  $('#categories').replaceChildren(...categories.map(name => {
    const count = name === 'All' ? catalog.assets.filter(a => a.kind !== 'Files').length : catalog.assets.filter(a => a.kind === name).length;
    const node = button(name, () => { category = name; limit = 96; render(); }, category === name ? 'active' : '');
    node.append(element('span', 'category-count', String(count))); node.setAttribute('aria-current', category === name ? 'true' : 'false'); return node;
  }));
}
function assetCard(asset) {
  const node = button('', () => showDetail(asset), `asset-card ${asset.kind.toLowerCase()}`);
  const preview = element('div', 'preview');
  if (asset.rgba) {
    const canvas = pixelCanvas(asset); canvas.style.width = `${asset.width * scale}px`; canvas.style.height = `${asset.height * scale}px`; preview.append(canvas);
  } else if (asset.kind === 'Maps') {
    const full = drawMap(asset), thumbnail = element('canvas');
    const ratio = Math.min(1, 360 / Math.max(full.width, full.height));
    thumbnail.width = Math.round(full.width * ratio); thumbnail.height = Math.round(full.height * ratio);
    const ctx = thumbnail.getContext('2d'); ctx.imageSmoothingEnabled = false; ctx.drawImage(full, 0, 0, thumbnail.width, thumbnail.height);
    thumbnail.setAttribute('role', 'img'); thumbnail.setAttribute('aria-label', `${asset.name} map`);
    preview.append(thumbnail);
  }
  else if (asset.kind === 'Sounds') preview.append(waveform(asset), element('span', 'play-mark', '▶'));
  else if (asset.text) preview.append(element('pre', 'text-preview', asset.text.slice(0, 260)));
  else preview.append(element('span', 'file-mark', asset.kind === 'Data' ? '≡' : '↳'));
  const info = element('div', 'card-info'); info.append(element('strong', '', asset.name));
  let metadata = asset.rgba ? `${asset.width} × ${asset.height} px` : asset.kind === 'Maps' ? `${asset.width} × ${asset.height} tiles` : asset.kind === 'Sounds' ? `${(asset.divisors.length / asset.rate).toFixed(2)} s · PC speaker` : asset.bytes ? `${asset.bytes.length.toLocaleString()} bytes` : asset.source;
  info.append(element('span', '', metadata));
  const number = element('span', 'card-id', asset.id !== undefined ? String(asset.id).padStart(3, '0') : asset.kind);
  node.append(preview, info, number); return node;
}
function render() {
  renderNavigation();
  $('#stats').replaceChildren(...[['Tiles', 'terrain & objects'], ['Sprites', 'character frames'], ['Sounds', 'speaker effects'], ['Maps', 'places to explore']].map(([kind, label]) => {
    const node = element('div', 'stat'); node.append(element('strong', '', String(catalog.assets.filter(a => a.kind === kind).length)), element('span', '', label)); return node;
  }));
  $('#errors').replaceChildren(...catalog.errors.map(message => element('p', 'error', message)));
  const query = $('#search').value.toLowerCase().trim();
  const matches = catalog.assets.filter(a => (category === 'All' ? a.kind !== 'Files' : a.kind === category) && `${a.name} ${a.source} ${a.id ?? ''}`.toLowerCase().includes(query));
  $('#result-count').textContent = `${matches.length.toLocaleString()} ${category === 'All' ? 'assets' : category.toLowerCase()}${query ? ' matching your search' : ''}`;
  const grid = $('#asset-grid'); grid.className = `asset-grid category-${category.toLowerCase()}`;
  grid.replaceChildren(...matches.slice(0, limit).map(assetCard));
  if (!matches.length) {
    const empty = element('div', 'empty-state'); empty.append(element('h2', '', files.size ? 'No matching assets' : 'Your archive starts here'), element('p', '', files.size ? 'Try another category or search.' : 'Choose the original game folder. Your files stay on this computer.')); grid.append(empty);
  }
  if (matches.length > limit) grid.append(button(`Show more · ${matches.length - limit} remaining`, () => { limit += 96; render(); }, 'load-more'));
}
function describe(asset) {
  const list = element('dl', 'metadata');
  const values = { Source: asset.source, Category: asset.kind };
  if (asset.id !== undefined) values.Index = asset.id;
  if (asset.rgba) values.Dimensions = `${asset.width} × ${asset.height} pixels`;
  if (asset.offset !== undefined) values['Plane offset'] = `0x${asset.offset.toString(16).toUpperCase()}`;
  if (asset.hitbox) values['Collision bounds'] = asset.hitbox.join(', ');
  if (asset.kind === 'Sounds') { values['Duration'] = `${(asset.divisors.length / asset.rate).toFixed(3)} seconds`; values['Update rate'] = `${asset.rate} Hz`; values.Priority = asset.priority; }
  Object.entries(values).forEach(([key, value]) => list.append(element('dt', '', key), element('dd', '', String(value))));
  $('#detail-meta').replaceChildren(list);
}
function showDetail(asset) {
  clearInterval(animationTimer); detailAsset = asset;
  $('#detail-kind').textContent = asset.kind; $('#detail-title').textContent = asset.name;
  const body = $('#detail-body'); body.replaceChildren(); describe(asset);
  const actions = element('div', 'detail-actions');
  if (asset.rgba) {
    const stage = element('div', 'detail-stage checkerboard'), canvas = pixelCanvas(asset);
    let detailScale = asset.width <= 64 ? Math.max(4, scale) : scale;
    const updateSize = () => { canvas.style.width = `${canvas.width * detailScale}px`; canvas.style.height = `${canvas.height * detailScale}px`; };
    updateSize(); stage.append(canvas); body.append(stage);
    const zoom = element('select'); zoom.setAttribute('aria-label', 'Image zoom');
    for (const value of [1,2,3,4,6,8,12]) { const option = element('option', '', `${value}×`); option.value = value; zoom.append(option); }
    zoom.value = detailScale;
    zoom.addEventListener('change', () => { detailScale = Number(zoom.value); updateSize(); });
    actions.append(zoom, button('Download PNG', () => exportPNG(canvas, asset.name)));
    if (asset.kind === 'Sprites') {
      const hitbox = element('label', 'toggle'); const input = element('input'); input.type = 'checkbox';
      hitbox.append(input, document.createTextNode(' Show collision bounds'));
      input.addEventListener('change', () => {
        clearInterval(animationTimer);
        canvas.width = asset.width; canvas.height = asset.height; updateSize();
        canvas.getContext('2d').drawImage(bitmapCache.get(asset), 0, 0);
        if (input.checked) { const [x, y, x2, y2] = asset.hitbox; const ctx = canvas.getContext('2d'); ctx.strokeStyle = '#ff6363'; ctx.lineWidth = 1; ctx.strokeRect(Math.floor(x) + .5, Math.floor(y) + .5, x2 - x, y2 - y); }
      });
      actions.append(hitbox);
      const base = asset.name.replace(/\d+$/, '');
      const frames = catalog.assets.filter(a => a.kind === 'Sprites' && a.name.replace(/\d+$/, '') === base);
      if (frames.length > 1) {
        let active = false, index = 0;
        const animate = button(`Animate ${frames.length} frames`, () => {
          active = !active; clearInterval(animationTimer); input.checked = false;
          animate.textContent = active ? 'Stop animation' : `Animate ${frames.length} frames`;
          if (active) animationTimer = setInterval(() => {
            const frame = frames[index++ % frames.length];
            const source = pixelCanvas(frame); canvas.width = frame.width; canvas.height = frame.height; canvas.getContext('2d').drawImage(source, 0, 0); updateSize();
          }, 150);
        }); actions.append(animate);
      }
    }
  } else if (asset.kind === 'Maps') {
    const stage = element('div', 'map-stage'), canvas = drawMap(asset);
    stage.append(canvas); body.append(stage);
    const info = element('p', 'map-position', 'Move across the map to inspect tile and object IDs.'); body.append(info);
    const toggle = element('label', 'toggle'), input = element('input'); input.type = 'checkbox'; toggle.append(input, document.createTextNode(' Show object IDs'));
    input.addEventListener('change', () => canvas.getContext('2d').drawImage(drawMap(asset, input.checked), 0, 0));
    const zoom = element('select'); zoom.setAttribute('aria-label', 'Map zoom');
    for (const value of [.25,.5,1,2,3]) { const option = element('option', '', `${value}×`); option.value = value; zoom.append(option); }
    function setZoom(value) { zoom.value = value; canvas.style.width = `${canvas.width * value}px`; canvas.style.height = `${canvas.height * value}px`; }
    setZoom(Math.min(1, Math.max(.25, Math.floor((innerWidth * .8 / canvas.width) * 4) / 4)));
    zoom.addEventListener('change', () => setZoom(Number(zoom.value)));
    canvas.addEventListener('mousemove', event => {
      const rect = canvas.getBoundingClientRect(), x = Math.floor((event.clientX - rect.left) / rect.width * asset.width), y = Math.floor((event.clientY - rect.top) / rect.height * asset.height), i = y * asset.width + x;
      info.textContent = `Column ${x} · Row ${y} · Tile ${asset.tiles[i]} · Object ${asset.objects[i]}`;
    });
    actions.append(toggle, zoom, button('Download map PNG', () => exportPNG(canvas, asset.name)));
    if (!catalog.graphics) body.prepend(element('p', 'error', 'Load EGAHEAD, EGALATCH, and EGASPRIT to render map tiles.'));
  } else if (asset.kind === 'Sounds') {
    body.append(waveform(asset));
    const play = button('Play sound', () => playSound(asset, play), 'primary'); play.dataset.audioState = '';
    const volume = element('input'); volume.id = 'volume'; volume.type = 'range'; volume.min = 0; volume.max = 1; volume.step = .05; volume.value = .6; volume.setAttribute('aria-label', 'Volume');
    volume.addEventListener('input', () => { if (gain) gain.gain.value = Number(volume.value); });
    const label = element('label', 'volume'); label.append(document.createTextNode('Volume '), volume);
    actions.append(play, button('Stop', stopAudio), label, button('Download WAV', () => exportWAV(asset)));
  } else if (asset.text !== undefined) body.append(element('pre', 'full-text', asset.text));
  else if (asset.scores) {
    const table = element('table'); const header = element('tr'); ['Name', 'Score', 'Parts', 'Cities'].forEach(t => header.append(element('th', '', t))); table.append(header);
    asset.scores.forEach(row => { const tr = element('tr'); [row.name, row.score, row.items.join(' / '), row.cities].forEach(v => tr.append(element('td', '', String(v)))); table.append(tr); }); body.append(table);
  } else if (asset.save) body.append(element('pre', 'full-text', JSON.stringify(asset.save, null, 2)));
  else if (asset.bytes) {
    body.append(element('p', 'file-note', asset.note));
    let hex = '';
    for (let offset = 0; offset < Math.min(asset.bytes.length, 4096); offset += 16) {
      const row = asset.bytes.subarray(offset, offset + 16);
      hex += offset.toString(16).padStart(6, '0') + '  ' + [...row].map(b => b.toString(16).padStart(2, '0')).join(' ').padEnd(47) + '  ' + [...row].map(b => b >= 32 && b < 127 ? String.fromCharCode(b) : '.').join('') + '\n';
    }
    body.append(element('pre', 'hex-view', hex));
    if (asset.bytes.length > 4096) body.append(element('p', 'file-note', 'Previewing the first 4,096 bytes. Download contains the complete file.'));
    actions.append(button('Download original', () => saveBlob(new Blob([asset.bytes]), asset.name)));
  }
  body.append(actions);
  if (!$('#detail').open) $('#detail').showModal();
}
async function importFiles(selected) {
  const version = ++importVersion; status('Reading your files…');
  try {
    const entries = await Promise.all([...selected].filter(f => !f.name.startsWith('.')).map(async f => [f.name.toUpperCase(), new Uint8Array(await f.arrayBuffer())]));
    if (version !== importVersion) return;
    if (!entries.length) { status('No files selected.'); return; }
    // Merge batches so missing companion files can be added with the file picker.
    for (const [name, bytes] of entries) files.set(name, bytes);
    loadCatalog();
  } catch (error) { status(`Could not read files: ${error.message}`); }
}
function loadCatalog() {
  stopAudio(); clearInterval(animationTimer); $('#detail').close(); detailAsset = null;
  catalog = createCatalog(files); limit = 96;
  const count = catalog.assets.filter(a => a.kind !== 'Files').length;
  status(`${files.size} original files · ${count.toLocaleString()} decoded assets${catalog.errors.length ? ` · ${catalog.errors.length} decoding issue(s)` : ' · Ready to explore'}`);
  render();
}
async function loadLocal() {
  const version = ++importVersion; const node = $('#local-load'); node.disabled = true; status('Opening the local game archive…');
  try {
    const response = await fetch(`${import.meta.env.BASE_URL}__local_game/`);
    if (!response.ok || !response.headers.get('content-type')?.includes('application/json')) throw new Error('Choose your game folder. Automatic loading is available on the Vite development server.');
    const names = await response.json();
    const entries = await Promise.all(names.map(async name => {
      const file = await fetch(`${import.meta.env.BASE_URL}__local_game/${encodeURIComponent(name)}`);
      if (!file.ok) throw new Error(`Cannot read ${name}`);
      return [name.toUpperCase(), new Uint8Array(await file.arrayBuffer())];
    }));
    if (version !== importVersion) return;
    files = new Map(entries); loadCatalog();
  } catch (error) { if (version === importVersion) status(error.message); }
  finally { node.disabled = false; }
}
$('#file-input').addEventListener('change', event => { importFiles(event.target.files); event.target.value = ''; });
$('#folder-input').addEventListener('change', event => { importFiles(event.target.files); event.target.value = ''; });
$('#choose-files').addEventListener('click', () => $('#file-input').click());
$('#choose-folder').addEventListener('click', () => $('#folder-input').click());
$('#local-load').addEventListener('click', loadLocal);
$('#search').addEventListener('input', () => { limit = 96; render(); });
$('#scale').addEventListener('change', event => { scale = Number(event.target.value); render(); if (detailAsset && $('#detail').open) showDetail(detailAsset); });
$('#stop-audio').addEventListener('click', stopAudio);
$('#close-detail').addEventListener('click', () => $('#detail').close());
$('#detail').addEventListener('close', () => { clearInterval(animationTimer); stopAudio(); detailAsset = null; });
$('#detail').addEventListener('click', event => { if (event.target === $('#detail')) { const r = $('#detail').getBoundingClientRect(); if (event.clientX < r.left || event.clientX > r.right || event.clientY < r.top || event.clientY > r.bottom) $('#detail').close(); } });
document.addEventListener('dragover', event => { event.preventDefault(); });
document.addEventListener('drop', event => { event.preventDefault(); if (event.dataTransfer.files.length) importFiles(event.dataTransfer.files); });
render();
if (import.meta.env.DEV) loadLocal();
else $('#local-load').hidden = true;

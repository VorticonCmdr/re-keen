import './viewer.css';
import { createCatalog } from './catalog.js';
import { soundSamples, cp437, EGA_PALETTE } from './formats.js';
import { describeTile } from './executable.js';
import { icon, hydrate } from './icons.js';

const $ = selector => document.querySelector(selector);
const CATEGORIES = ['All', 'Sprites', 'Tiles', 'Pictures', 'Screens', 'Font', 'Maps', 'Sounds', 'Text', 'Data', 'Files'];
const LAYOUT = { Tiles: 'dense', Font: 'dense', Pictures: 'wide', Maps: 'wide', Screens: 'wide', Text: 'wide' };
const BATCH = 160, OVERVIEW = 12;
let files = new Map(), catalog = { assets: [], errors: [], graphics: null, tileInfo: null };
let category = 'All', scale = 2, importVersion = 0;
let queue = [], visible = [], detailAsset = null, detailCleanup = null;
let audioContext, audioSource, gain, playingKey = null, volume = 0.6;
const cache = new WeakMap();

function element(tag, className, text) {
  const node = document.createElement(tag);
  if (className) node.className = className;
  if (text !== undefined) node.textContent = text;
  return node;
}
function button(label, action, className = '', iconName = null) {
  const node = element('button', className);
  if (iconName) node.append(icon(iconName));
  if (label) node.append(element('span', '', label));
  node.addEventListener('click', action);
  return node;
}
function toast(message, error = false) {
  const node = element('div', `toast${error ? ' error' : ''}`, message);
  $('#toasts').append(node);
  setTimeout(() => node.remove(), error ? 6000 : 2600);
}
const plural = (count, word) => `${count.toLocaleString()} ${word}${count === 1 ? '' : 's'}`;

// ---------- Rendering of decoded data ----------
function sourceCanvas(asset) {
  let canvas = cache.get(asset);
  if (!canvas) {
    canvas = element('canvas'); canvas.width = asset.width; canvas.height = asset.height;
    canvas.getContext('2d').putImageData(new ImageData(asset.rgba, asset.width, asset.height), 0, 0);
    cache.set(asset, canvas);
  }
  return canvas;
}
function copyCanvas(source, label) {
  const canvas = element('canvas'); canvas.width = source.width; canvas.height = source.height;
  canvas.getContext('2d').drawImage(source, 0, 0);
  canvas.setAttribute('role', 'img'); canvas.setAttribute('aria-label', label);
  return canvas;
}
const colour = index => `rgb(${EGA_PALETTE[index].join(' ')})`;
// Text-mode cells drawn at 2× (16 × 32 per cell). Block and shade characters are
// drawn geometrically so they tile without seams; other glyphs use a system font.
function screenCanvas(asset, blinkOff = false) {
  const key = blinkOff ? 'off' : 'on';
  const store = cache.get(asset) || {};
  if (store[key]) return store[key];
  const cw = 16, ch = 32, canvas = element('canvas'); canvas.width = asset.columns * cw; canvas.height = asset.rows * ch;
  const ctx = canvas.getContext('2d');
  ctx.font = `${ch * 0.82}px ui-monospace, 'SF Mono', Menlo, Consolas, 'DejaVu Sans Mono', monospace`; ctx.textAlign = 'center'; ctx.textBaseline = 'alphabetic';
  for (let i = 0; i < asset.columns * asset.rows; i++) {
    const code = asset.cells[i * 2], attribute = asset.cells[i * 2 + 1];
    const x = i % asset.columns * cw, y = Math.floor(i / asset.columns) * ch;
    ctx.fillStyle = colour(attribute >> 4 & 7); ctx.fillRect(x, y, cw, ch);
    if (code === 0 || code === 32 || code === 255 || (attribute & 128 && blinkOff)) continue;
    ctx.fillStyle = colour(attribute & 15);
    if (code >= 0xB0 && code <= 0xB2) { ctx.globalAlpha = [.3, .5, .72][code - 0xB0]; ctx.fillRect(x, y, cw, ch); ctx.globalAlpha = 1; }
    else if (code === 0xDB) ctx.fillRect(x, y, cw, ch);
    else if (code === 0xDC) ctx.fillRect(x, y + ch / 2, cw, ch / 2);
    else if (code === 0xDF) ctx.fillRect(x, y, cw, ch / 2);
    else if (code === 0xDD) ctx.fillRect(x, y, cw / 2, ch);
    else if (code === 0xDE) ctx.fillRect(x + cw / 2, y, cw / 2, ch);
    else ctx.fillText(cp437(code), x + cw / 2, y + ch * 0.76, cw * 1.15);
  }
  store[key] = canvas; cache.set(asset, store);
  return canvas;
}
function mapCanvas(asset, { objects = false, collision = false } = {}) {
  const canvas = element('canvas'); canvas.width = asset.width * 16; canvas.height = asset.height * 16;
  const ctx = canvas.getContext('2d'), tiles = catalog.graphics?.tiles, info = catalog.tileInfo?.tiles;
  for (let i = 0; i < asset.tiles.length; i++) {
    const x = i % asset.width * 16, y = Math.floor(i / asset.width) * 16, id = asset.tiles[i], tile = tiles?.[id];
    if (tile) ctx.drawImage(sourceCanvas(tile), x, y);
    else { ctx.fillStyle = `hsl(${id * 37 % 360} 22% ${22 + id % 3 * 6}%)`; ctx.fillRect(x, y, 16, 16); }
    const flags = collision && info?.[id];
    if (flags) {
      if (flags.behaviour === 1) { ctx.fillStyle = '#ff3b3b66'; ctx.fillRect(x, y, 16, 16); }
      else if (flags.behaviour > 1) { ctx.fillStyle = '#50e0ff55'; ctx.fillRect(x, y, 16, 16); }
      // Outline outer faces only; an edge shared with another solid face is interior.
      const cx = i % asset.width, cy = Math.floor(i / asset.width);
      const at = (dx, dy) => cx + dx < 0 || cy + dy < 0 || cx + dx >= asset.width || cy + dy >= asset.height ? null : info[asset.tiles[i + dy * asset.width + dx]];
      ctx.fillStyle = '#ff4fd8';
      if (flags.top && !at(0, -1)?.bottom) ctx.fillRect(x, y, 16, 2);
      if (flags.bottom && !at(0, 1)?.top) ctx.fillRect(x, y + 14, 16, 2);
      if (flags.left && !at(-1, 0)?.right) ctx.fillRect(x, y, 2, 16);
      if (flags.right && !at(1, 0)?.left) ctx.fillRect(x + 14, y, 2, 16);
    }
    if (objects && asset.objects[i]) {
      const label = String(asset.objects[i]);
      ctx.fillStyle = asset.objects[i] === 255 ? '#7fd1a8' : '#f0b860'; ctx.fillRect(x, y, 16, 16);
      ctx.fillStyle = '#10151d'; ctx.font = `bold ${label.length > 2 ? 7 : 9}px monospace`; ctx.textAlign = 'center'; ctx.fillText(label, x + 8, y + 11);
    }
  }
  return canvas;
}
function mapThumbnail(asset) {
  let thumbnail = cache.get(asset);
  if (!thumbnail) {
    const full = mapCanvas(asset), ratio = Math.min(1, 520 / Math.max(full.width, full.height));
    thumbnail = element('canvas'); thumbnail.width = Math.round(full.width * ratio); thumbnail.height = Math.round(full.height * ratio);
    thumbnail.getContext('2d').drawImage(full, 0, 0, thumbnail.width, thumbnail.height);
    cache.set(asset, thumbnail);
  }
  const copy = copyCanvas(thumbnail, `${asset.name} map`); copy.style.imageRendering = 'auto';
  return copy;
}
function waveform(asset, width = 320, height = 96, className = 'waveform') {
  const canvas = element('canvas', className); canvas.width = width; canvas.height = height;
  const ctx = canvas.getContext('2d'); ctx.fillStyle = '#7fd1a8';
  const bars = Math.floor(width / 3);
  for (let bar = 0; bar < bars; bar++) {
    const divisor = asset.divisors[Math.min(asset.divisors.length - 1, Math.floor(bar / bars * asset.divisors.length))];
    // Bar height follows pitch on a logarithmic scale; silence is a hairline.
    const size = divisor ? Math.min(height * .46, Math.max(3, (Math.log2(1193181 / divisor) - 5) * height * .055)) : 1;
    ctx.fillRect(bar * 3, height / 2 - size, 2, size * 2);
  }
  canvas.setAttribute('role', 'img'); canvas.setAttribute('aria-label', `${asset.name} pitch outline`);
  return canvas;
}

// ---------- Audio ----------
function reflectAudio() {
  for (const node of document.querySelectorAll('[data-play]')) {
    const playing = node.dataset.play === playingKey;
    node.classList.toggle('playing', playing);
    node.replaceChildren(icon(playing ? 'stop' : 'play'), ...(node.dataset.label ? [element('span', '', playing ? 'Stop' : node.dataset.label)] : []));
    node.setAttribute('aria-label', `${playing ? 'Stop' : 'Play'} ${node.dataset.name}`);
  }
  $('#stop-audio').hidden = !playingKey;
}
function stopAudio() {
  if (audioSource) { audioSource.onended = null; audioSource.stop(); audioSource = null; }
  playingKey = null; reflectAudio();
}
async function toggleSound(asset) {
  if (playingKey === asset.key) { stopAudio(); return; }
  try {
    stopAudio();
    audioContext ||= new AudioContext(); await audioContext.resume();
    const samples = soundSamples(asset, audioContext.sampleRate);
    if (!samples.length) return;
    const buffer = audioContext.createBuffer(1, samples.length, audioContext.sampleRate);
    buffer.copyToChannel(samples, 0);
    if (!gain) { gain = audioContext.createGain(); gain.connect(audioContext.destination); }
    gain.gain.value = volume;
    const source = audioContext.createBufferSource(); source.buffer = buffer; source.connect(gain);
    source.onended = () => { if (audioSource === source) { audioSource = null; playingKey = null; reflectAudio(); } };
    audioSource = source; playingKey = asset.key; source.start(); reflectAudio();
  } catch (error) { toast(`Audio could not start: ${error.message}`, true); }
}
function playButton(asset, label = '') {
  const node = element('button', label ? 'primary' : 'card-play');
  node.dataset.play = asset.key; node.dataset.name = asset.name; if (label) node.dataset.label = label;
  node.addEventListener('click', event => { event.stopPropagation(); toggleSound(asset); });
  return node;
}

// ---------- Export ----------
function saveBlob(blob, filename) {
  const url = URL.createObjectURL(blob), link = element('a'); link.href = url; link.download = filename;
  document.body.append(link); link.click(); link.remove();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
}
const fileBase = asset => `${asset.source.replace(/\.\w+$/, '')}-${String(asset.name).replace(/[^\w.-]+/g, '_')}`.toLowerCase();
function exportPNG(canvas, asset) { canvas.toBlob(blob => { if (blob) saveBlob(blob, `${fileBase(asset)}.png`); }); }
async function copyPNG(canvas) {
  try {
    const blob = await new Promise(resolve => canvas.toBlob(resolve));
    await navigator.clipboard.write([new ClipboardItem({ 'image/png': blob })]); toast('Image copied.');
  } catch { toast('This browser cannot copy images. Use Download instead.', true); }
}
async function copyText(text) {
  try { await navigator.clipboard.writeText(text); toast('Text copied.'); } catch { toast('Copying is not available here.', true); }
}
function exportWAV(asset) {
  const samples = soundSamples(asset), bytes = new ArrayBuffer(44 + samples.length * 2), v = new DataView(bytes);
  const tag = (offset, value) => [...value].forEach((c, i) => v.setUint8(offset + i, c.charCodeAt(0)));
  tag(0, 'RIFF'); v.setUint32(4, bytes.byteLength - 8, true); tag(8, 'WAVE'); tag(12, 'fmt ');
  v.setUint32(16, 16, true); v.setUint16(20, 1, true); v.setUint16(22, 1, true);
  v.setUint32(24, 44100, true); v.setUint32(28, 88200, true); v.setUint16(32, 2, true); v.setUint16(34, 16, true);
  tag(36, 'data'); v.setUint32(40, samples.length * 2, true);
  samples.forEach((sample, i) => v.setInt16(44 + i * 2, Math.round(sample * 32767), true));
  saveBlob(new Blob([bytes], { type: 'audio/wav' }), `${fileBase(asset)}.wav`);
}

// ---------- Collection ----------
function subtitle(asset) {
  if (asset.kind === 'Screens') return `${asset.columns} × ${asset.rows} text cells`;
  if (asset.kind === 'Tiles' && asset.info) { const d = describeTile(asset.info); return asset.info.behaviour ? d.behaviour : asset.info.top || asset.info.left ? `Solid: ${d.solid.toLowerCase()}` : 'Background'; }
  if (asset.rgba) return `${asset.width} × ${asset.height} px`;
  if (asset.kind === 'Maps') return `${asset.width} × ${asset.height} tiles`;
  if (asset.kind === 'Sounds') return `${(asset.divisors.length / asset.rate).toFixed(2)} s`;
  if (asset.bytes) return `${asset.bytes.length.toLocaleString()} bytes`;
  if (asset.tileInfo) return `${asset.tileInfo.tiles.length} tiles · ${asset.source}`;
  return asset.source;
}
function assetCard(asset) {
  const card = element('div', 'card'), open = element('button', 'card-open'), preview = element('div', 'preview');
  open.addEventListener('click', () => showDetail(asset));
  if (asset.kind === 'Screens') { const canvas = copyCanvas(screenCanvas(asset), asset.name); canvas.style.imageRendering = 'auto'; preview.append(canvas); }
  else if (asset.rgba) {
    const canvas = copyCanvas(sourceCanvas(asset), asset.name);
    canvas.style.width = `${asset.width * scale}px`; canvas.dataset.pixels = asset.width; preview.append(canvas);
  }
  else if (asset.kind === 'Maps') preview.append(mapThumbnail(asset));
  else if (asset.kind === 'Sounds') { preview.classList.add('plain'); preview.append(waveform(asset)); }
  else if (asset.text) { preview.classList.add('plain'); preview.append(element('pre', 'text-preview', asset.text.slice(0, 400))); }
  else { preview.classList.add('plain'); const mark = element('span', 'file-mark'); mark.append(icon(asset.kind === 'Data' ? 'grid' : 'file', 36)); preview.append(mark); }
  const info = element('div', 'card-info');
  info.append(element('strong', '', asset.kind === 'Tiles' || (asset.kind === 'Font' && !asset.sheet) ? String(asset.id) : asset.name), element('span', '', subtitle(asset)));
  open.title = `${asset.name} · ${subtitle(asset)}`;
  open.append(preview, info); card.append(open);
  if (asset.kind === 'Sounds') card.append(playButton(asset));
  return card;
}
function matches() {
  const query = $('#search').value.toLowerCase().trim();
  return catalog.assets.filter(a => (category === 'All' ? a.kind !== 'Files' || query : a.kind === category)
    && (!query || `${a.name} ${a.source} ${a.kind} ${a.id ?? ''} ${a.info ? describeTile(a.info).behaviour : ''}`.toLowerCase().includes(query)));
}
function appendBatch() {
  const grid = $('#asset-grid');
  grid.append(...queue.splice(0, BATCH).map(item => item.nodeType ? item : assetCard(item)));
  reflectAudio();
}
function renderNavigation() {
  const nodes = [];
  for (const name of CATEGORIES) {
    const count = name === 'All' ? catalog.assets.filter(a => a.kind !== 'Files').length : catalog.assets.filter(a => a.kind === name).length;
    if (name === 'Files') nodes.push(element('hr'));
    const node = element('button'); node.append(element('span', '', name), element('span', 'count', count.toLocaleString()));
    node.setAttribute('aria-current', category === name); node.disabled = !count && name !== 'All';
    node.addEventListener('click', () => { category = name; render(); $('#main').scrollTop = 0; });
    nodes.push(node);
  }
  const privacy = element('p', 'privacy'); privacy.append(icon('shield'), element('span', '', 'Files are read in your browser and never uploaded.'));
  $('#categories').replaceChildren(...nodes, privacy);
}
function emptyState() {
  const node = element('div', 'empty');
  if (!files.size) {
    const row = element('div', 'row');
    row.append(button('Open game folder', () => $('#folder-input').click(), 'primary', 'folder'), button('Choose files', () => $('#file-input').click(), '', 'file'));
    node.append(element('h2', '', 'Open your copy of Commander Keen'), element('p', '', 'Choose the folder that contains KEEN1.EXE and the .CK1 files, or drop the files anywhere on this page.'), row, element('small', '', 'Everything is decoded locally from your original files. Nothing is uploaded.'));
  } else node.append(element('h2', '', 'Nothing matches'), element('p', '', 'Try a different search or category.'), button('Clear search', () => { $('#search').value = ''; category = 'All'; render(); }));
  return node;
}
function render() {
  renderNavigation();
  const query = $('#search').value.trim(), found = matches(), grid = $('#asset-grid');
  $('#heading').textContent = query ? `Results for “${query}”` : category === 'All' ? 'All assets' : category;
  $('#errors').replaceChildren(...catalog.errors.map(message => element('p', 'error', message)));
  grid.className = `asset-grid ${category === 'All' ? '' : LAYOUT[category] || ''}`;
  grid.replaceChildren(); queue = []; visible = found;
  if (!found.length) { grid.className = ''; grid.append(emptyState()); }
  else if (category === 'All') {
    // Overview: a short row per category, or every match while searching.
    visible = [];
    for (const kind of CATEGORIES.slice(1)) {
      const group = found.filter(a => a.kind === kind);
      if (!group.length) continue;
      const shown = query ? group : group.slice(0, OVERVIEW), title = element('div', 'group-title');
      title.append(element('span', '', kind), element('span', 'muted', group.length.toLocaleString()));
      if (shown.length < group.length) title.append(button(`View all`, () => { category = kind; render(); $('#main').scrollTop = 0; }));
      queue.push(title, ...shown); visible.push(...shown);
    }
  } else queue = [...found];
  appendBatch();
  $('#status').textContent = files.size ? `${plural(found.length, 'item')}${query && category !== 'All' ? ` in ${category}` : ''} · ${plural(files.size, 'file')} loaded${catalog.errors.length ? ` · ${plural(catalog.errors.length, 'problem')}` : ''}` : 'Open your game folder to begin.';
}
new IntersectionObserver(entries => { if (entries.some(entry => entry.isIntersecting) && queue.length) appendBatch(); }, { root: $('#main'), rootMargin: '600px' }).observe($('#sentinel'));

// ---------- Detail ----------
function metadata(asset, extra = {}) {
  const values = { Source: asset.source, Category: asset.kind };
  if (asset.id !== undefined && asset.id !== 'sheet') values.Index = asset.id;
  if (asset.kind === 'Screens') { values.Size = `${asset.columns} × ${asset.rows} cells`; values['Image offset'] = `0x${asset.offset.toString(16).toUpperCase()}`; values.Format = 'B800 text, BSAVE header'; }
  else if (asset.rgba) values.Size = `${asset.width} × ${asset.height} px`;
  if (asset.kind !== 'Screens' && typeof asset.offset === 'number') values['Plane offset'] = `0x${asset.offset.toString(16).toUpperCase()}`;
  if (asset.hitbox) values['Collision box'] = asset.hitbox.join(', ');
  if (asset.info) { const d = describeTile(asset.info); Object.assign(values, { Behaviour: d.behaviour, Solid: d.solid, 'Top surface': d.surface, Animation: d.frames }); }
  else if (asset.kind === 'Tiles') values.Properties = 'Add KEEN1.EXE to see them';
  if (asset.kind === 'Maps') { values.Size = `${asset.width} × ${asset.height} tiles`; values.Objects = asset.objects.filter(Boolean).length; }
  if (asset.kind === 'Sounds') { values.Duration = `${(asset.divisors.length / asset.rate).toFixed(3)} s`; values['Update rate'] = `${asset.rate} Hz`; values.Priority = asset.priority; values.Notes = asset.divisors.length; }
  if (asset.bytes) values.Length = `${asset.bytes.length.toLocaleString()} bytes`;
  Object.assign(values, extra);
  const list = element('dl', 'metadata');
  Object.entries(values).forEach(([key, value]) => list.append(element('dt', '', key), element('dd', '', String(value))));
  return list;
}
function field(label, control) { const node = element('label', 'field', label); node.append(control); return node; }
function select(values, current, format, onChange) {
  const node = element('select');
  for (const value of values) { const option = element('option', '', format(value)); option.value = value; node.append(option); }
  node.value = current; node.addEventListener('change', () => onChange(Number(node.value)));
  return node;
}
function row(...nodes) { const node = element('div', 'row'); node.append(...nodes); return node; }

function showImage(asset, body, actions) {
  const stage = element('div', 'stage checker'), canvas = copyCanvas(sourceCanvas(asset), asset.name);
  body.append(stage); stage.append(canvas);
  const fitted = Math.max(1, Math.min(16, Math.floor(Math.min((stage.clientWidth - 48) / asset.width, (stage.clientHeight - 48) / asset.height))));
  let zoom = fitted, timer = null;
  const size = () => { canvas.style.width = `${canvas.width * zoom}px`; canvas.style.height = `${canvas.height * zoom}px`; };
  const paint = (frame, box = false) => {
    canvas.width = frame.width; canvas.height = frame.height; size();
    const ctx = canvas.getContext('2d'); ctx.drawImage(sourceCanvas(frame), 0, 0);
    if (box) { const [x, y, x2, y2] = frame.hitbox; ctx.strokeStyle = '#ff4fd8'; ctx.strokeRect(Math.floor(x) + .5, Math.floor(y) + .5, x2 - x, y2 - y); }
  };
  size();
  actions.append(field('Zoom', select([...new Set([1, 2, 3, 4, 6, 8, 12, 16, fitted])].sort((a, b) => a - b), zoom, v => `${v}×${v === fitted ? ' (fit)' : ''}`, v => { zoom = v; size(); })));
  let frames = [];
  if (asset.kind === 'Sprites') {
    const base = asset.name.replace(/\d+$/, '');
    frames = catalog.assets.filter(a => a.kind === 'Sprites' && a.name.replace(/\d+$/, '') === base);
    const toggle = element('label', 'check'), input = element('input'); input.type = 'checkbox'; toggle.append(input, 'Show collision box');
    input.addEventListener('change', () => paint(asset, input.checked));
    actions.append(toggle);
  } else if (asset.kind === 'Tiles' && asset.info?.frames > 1) {
    // Animated tiles occupy consecutive indices; find this tile's group.
    const tiles = catalog.assets.filter(a => a.kind === 'Tiles');
    let start = asset.id; while (start > 0 && tiles[start - 1].info.frames === asset.info.frames && (asset.id - start + 1) % asset.info.frames) start--;
    frames = tiles.slice(start, start + asset.info.frames);
  }
  if (frames.length > 1) {
    let index = 0;
    const animate = button(`Play ${frames.length} frames`, () => {
      if (timer) { clearInterval(timer); timer = null; paint(asset); animate.lastChild.textContent = `Play ${frames.length} frames`; return; }
      animate.lastChild.textContent = 'Stop animation';
      timer = setInterval(() => paint(frames[index++ % frames.length]), 160);
    }, '', 'play');
    actions.append(animate);
  }
  actions.append(row(button('PNG', () => exportPNG(sourceCanvas(asset), asset), '', 'download'), button('Copy', () => copyPNG(sourceCanvas(asset)))));
  return () => clearInterval(timer);
}
function showScreen(asset, body, actions) {
  const stage = element('div', 'stage'), holder = element('div');
  let blinkOff = false, zoom = 1;
  const paint = () => { const canvas = copyCanvas(screenCanvas(asset, blinkOff), asset.name); canvas.style.width = `${asset.width * zoom}px`; canvas.style.imageRendering = 'auto'; holder.replaceChildren(canvas); };
  body.append(stage); stage.append(holder);
  zoom = stage.clientWidth - 48 >= asset.width * 2 ? 2 : stage.clientWidth - 48 >= asset.width ? 1 : 0.5; paint();
  actions.append(field('Zoom', select([0.5, 1, 1.5, 2], zoom, v => `${v * 100}%`, v => { zoom = v; paint(); })));
  const blinking = asset.cells.some((value, i) => i % 2 && value & 128);
  // Attribute bit 7 blinks on a real display; toggle the hidden phase to preview it.
  const timer = blinking ? setInterval(() => { blinkOff = !blinkOff; paint(); }, 500) : null;
  actions.append(row(button('PNG', () => exportPNG(screenCanvas(asset), asset), '', 'download'), button('Copy text', () => copyText(asset.text))),
    button('Download .BIN (4,000 bytes)', () => saveBlob(new Blob([asset.cells]), `${fileBase(asset)}.bin`), '', 'download'));
  const note = element('p', 'note', `Decoded from ${asset.source} after unpacking it in the browser. Characters are drawn with a system monospace font; block and shade cells are drawn geometrically.`);
  $('#detail-meta').append(note);
  return () => clearInterval(timer);
}
function showMap(asset, body, actions) {
  const stage = element('div', 'stage map'), status = element('div', 'stage-status', 'Hover the map to inspect a cell. Drag to pan.');
  const options = { objects: true, collision: false };
  let canvas, zoom = 1;
  const size = () => { canvas.style.width = `${canvas.width * zoom}px`; };
  const paint = () => { canvas = mapCanvas(asset, options); canvas.setAttribute('role', 'img'); canvas.setAttribute('aria-label', `${asset.name} map`); size(); stage.replaceChildren(canvas); };
  body.append(stage, status);
  zoom = [3, 2, 1.5, 1, .75, .5].find(v => asset.height * 16 * v <= stage.clientHeight) || .5; paint();
  const check = (label, key, enabled = true) => { const node = element('label', 'check'), input = element('input'); input.type = 'checkbox'; input.checked = options[key]; input.disabled = !enabled; input.addEventListener('change', () => { options[key] = input.checked; paint(); }); node.append(input, label); return node; };
  actions.append(field('Zoom', select([.5, .75, 1, 1.5, 2, 3], zoom, v => `${v * 100}%`, v => { zoom = v; size(); })),
    check('Object numbers', 'objects'), check(catalog.tileInfo ? 'Collision and hazards' : 'Collision (needs KEEN1.EXE)', 'collision', !!catalog.tileInfo),
    button('Download PNG', () => exportPNG(canvas, asset), '', 'download'));
  let drag = null;
  stage.addEventListener('pointerdown', event => { drag = { x: event.clientX, y: event.clientY, left: stage.scrollLeft, top: stage.scrollTop }; stage.setPointerCapture(event.pointerId); stage.classList.add('dragging'); });
  stage.addEventListener('pointerup', () => { drag = null; stage.classList.remove('dragging'); });
  stage.addEventListener('pointermove', event => {
    if (drag) { stage.scrollLeft = drag.left - (event.clientX - drag.x); stage.scrollTop = drag.top - (event.clientY - drag.y); return; }
    const rect = canvas.getBoundingClientRect(), x = Math.floor((event.clientX - rect.left) / rect.width * asset.width), y = Math.floor((event.clientY - rect.top) / rect.height * asset.height);
    if (x < 0 || y < 0 || x >= asset.width || y >= asset.height) return;
    const i = y * asset.width + x, info = catalog.tileInfo?.tiles[asset.tiles[i]], d = describeTile(info);
    status.textContent = `Column ${x}, row ${y} · Tile ${asset.tiles[i]}${d ? ` (${d.behaviour !== 'None' ? d.behaviour : d.solid === 'None' ? 'background' : `solid: ${d.solid.toLowerCase()}`})` : ''} · Object ${asset.objects[i] || 'none'}`;
  });
  if (!catalog.graphics) $('#detail-meta').append(element('p', 'note', 'Add EGAHEAD, EGALATCH and EGASPRIT to draw the real tiles.'));
}
function showSound(asset, body, actions) {
  const stage = element('div', 'stage'); stage.append(waveform(asset, 900, 200, 'big-wave')); body.append(stage);
  const slider = element('input'); slider.type = 'range'; slider.min = 0; slider.max = 1; slider.step = .05; slider.value = volume;
  slider.addEventListener('input', () => { volume = Number(slider.value); if (gain) gain.gain.value = volume; });
  actions.append(playButton(asset, 'Play'), field('Volume', slider), button('Download WAV', () => exportWAV(asset), '', 'download'));
  $('#detail-meta').append(element('p', 'note', 'Synthesised as a square wave from the original PC-speaker divisors. Bar height shows pitch.'));
}
function tileTable(asset) {
  const wrap = element('div', 'table-wrap'), table = element('table'), head = element('tr');
  ['Tile', '', 'Behaviour', 'Top', 'Right', 'Bottom', 'Left', 'Frames'].forEach(text => head.append(element('th', '', text))); table.append(head);
  const tiles = catalog.graphics?.tiles;
  for (const info of asset.tileInfo.tiles) {
    const d = describeTile(info), line = element('tr'), picture = element('td');
    if (tiles?.[info.id]) picture.append(copyCanvas(sourceCanvas(tiles[info.id]), `Tile ${info.id}`));
    line.append(element('td', '', String(info.id)), picture, element('td', '', d.behaviour), element('td', '', d.surface), ...['right', 'bottom', 'left'].map(side => element('td', '', info[side] ? 'Solid' : '·')), element('td', '', String(info.frames)));
    table.append(line);
  }
  wrap.append(table); return wrap;
}
function hexDump(bytes, limit = 4096) {
  let text = '';
  for (let offset = 0; offset < Math.min(bytes.length, limit); offset += 16) {
    const line = bytes.subarray(offset, offset + 16);
    text += `${offset.toString(16).padStart(6, '0')}  ${[...line].map(b => b.toString(16).padStart(2, '0')).join(' ').padEnd(47)}  ${[...line].map(b => b >= 32 && b < 127 ? String.fromCharCode(b) : '.').join('')}\n`;
  }
  return text;
}
function showDetail(asset) {
  detailCleanup?.(); detailCleanup = null; detailAsset = asset;
  const dialog = $('#detail'), body = $('#detail-body'), actions = $('#detail-actions'), meta = $('#detail-meta');
  $('#detail-kind').textContent = asset.kind; $('#detail-title').textContent = asset.name;
  const index = visible.indexOf(asset);
  $('#detail-position').textContent = index >= 0 ? `${index + 1} of ${visible.length.toLocaleString()}` : '';
  $('#previous').disabled = index <= 0; $('#next').disabled = index < 0 || index >= visible.length - 1;
  body.replaceChildren(); actions.replaceChildren(); meta.replaceChildren();
  if (!dialog.open) dialog.showModal(); // open first so stages can measure themselves
  body.scrollTop = 0;
  let extra = {};
  if (asset.kind === 'Screens') detailCleanup = showScreen(asset, body, actions);
  else if (asset.rgba) detailCleanup = showImage(asset, body, actions);
  else if (asset.kind === 'Maps') showMap(asset, body, actions);
  else if (asset.kind === 'Sounds') showSound(asset, body, actions);
  else if (asset.tileInfo) { body.append(tileTable(asset)); extra = { 'Image offset': `0x${asset.tileInfo.offset.toString(16).toUpperCase()}`, Layout: 'Six word arrays' }; meta.append(element('p', 'note', 'Located by structure inside the unpacked executable; no fixed offset is assumed.')); }
  else if (asset.text !== undefined) { body.append(element('pre', 'full-text', asset.text)); actions.append(button('Copy text', () => copyText(asset.text))); }
  else if (asset.scores) {
    const wrap = element('div', 'table-wrap'), table = element('table'), head = element('tr');
    ['#', 'Name', 'Score', 'Ship parts', 'Cities saved'].forEach(text => head.append(element('th', '', text))); table.append(head);
    asset.scores.forEach((entry, i) => { const line = element('tr'); [i + 1, entry.name, entry.score.toLocaleString(), entry.items.filter(Boolean).length, entry.cities].forEach(value => line.append(element('td', '', String(value)))); table.append(line); });
    wrap.append(table); body.append(wrap);
  }
  else if (asset.save) body.append(element('pre', 'full-text', JSON.stringify(asset.save, null, 2)));
  else if (asset.bytes) {
    body.append(element('pre', 'hex-view', hexDump(asset.bytes)));
    meta.append(element('p', 'note', asset.note));
    if (asset.bytes.length > 4096) meta.append(element('p', 'note muted', 'Showing the first 4,096 bytes.'));
    actions.append(button('Download original', () => saveBlob(new Blob([asset.bytes]), asset.name), '', 'download'));
    if (asset.unpacked) actions.append(button('Download unpacked image', () => saveBlob(new Blob([asset.unpacked]), `${asset.name.replace(/\.\w+$/, '')}-unpacked.bin`), '', 'download'));
  }
  meta.prepend(metadata(asset, extra));
  history.replaceState(null, '', `#${encodeURIComponent(asset.key)}`);
  reflectAudio();
}
function step(direction) { const next = visible[visible.indexOf(detailAsset) + direction]; if (next) { stopAudio(); showDetail(next); } }

// ---------- Loading ----------
function loadCatalog() {
  stopAudio(); if ($('#detail').open) $('#detail').close();
  catalog = createCatalog(files);
  if (category !== 'All' && !catalog.assets.some(a => a.kind === category)) category = 'All';
  render();
  const wanted = decodeURIComponent(location.hash.slice(1)), asset = wanted && catalog.assets.find(a => a.key === wanted);
  if (asset) showDetail(asset);
}
async function importFiles(selected) {
  const version = ++importVersion;
  try {
    const entries = await Promise.all([...selected].filter(f => !f.name.startsWith('.')).map(async f => [f.name.toUpperCase(), new Uint8Array(await f.arrayBuffer())]));
    if (version !== importVersion) return;
    if (!entries.length) { toast('No files were selected.'); return; }
    // Batches merge so a missing companion file can be added afterwards.
    for (const [name, bytes] of entries) files.set(name, bytes);
    loadCatalog(); toast(`Added ${plural(entries.length, 'file')}.`);
  } catch (error) { toast(`Could not read files: ${error.message}`, true); }
}
async function loadLocal(quiet = false) {
  const version = ++importVersion, node = $('#local-load'); node.disabled = true;
  try {
    const response = await fetch(`${import.meta.env.BASE_URL}__local_game/`);
    if (!response.ok || !response.headers.get('content-type')?.includes('application/json')) throw new Error('No local game folder is available.');
    const names = await response.json();
    const entries = await Promise.all(names.map(async name => {
      const file = await fetch(`${import.meta.env.BASE_URL}__local_game/${encodeURIComponent(name)}`);
      if (!file.ok) throw new Error(`Cannot read ${name}`);
      return [name.toUpperCase(), new Uint8Array(await file.arrayBuffer())];
    }));
    if (version !== importVersion) return;
    files = new Map(entries); loadCatalog();
    if (!quiet) toast(`Reloaded ${plural(entries.length, 'file')} from the local game folder.`);
  } catch (error) { if (version === importVersion && !quiet) toast(error.message, true); }
  finally { node.disabled = false; }
}

hydrate();
for (const id of ['#file-input', '#folder-input']) $(id).addEventListener('change', event => { importFiles(event.target.files); event.target.value = ''; });
$('#choose-files').addEventListener('click', () => $('#file-input').click());
$('#choose-folder').addEventListener('click', () => $('#folder-input').click());
$('#local-load').addEventListener('click', () => loadLocal());
$('#search').addEventListener('input', () => { render(); $('#main').scrollTop = 0; });
$('#scale').addEventListener('input', event => {
  scale = Number(event.target.value); $('#scale-value').textContent = `${scale}×`;
  for (const canvas of document.querySelectorAll('#asset-grid canvas[data-pixels]')) canvas.style.width = `${canvas.dataset.pixels * scale}px`;
});
$('#stop-audio').addEventListener('click', stopAudio);
$('#close-detail').addEventListener('click', () => $('#detail').close());
$('#previous').addEventListener('click', () => step(-1));
$('#next').addEventListener('click', () => step(1));
$('#detail').addEventListener('close', () => { detailCleanup?.(); detailCleanup = null; stopAudio(); detailAsset = null; history.replaceState(null, '', location.pathname + location.search); });
$('#detail').addEventListener('click', event => { if (event.target === $('#detail')) $('#detail').close(); });
document.addEventListener('keydown', event => {
  const typing = ['INPUT', 'SELECT', 'TEXTAREA'].includes(document.activeElement?.tagName);
  if ($('#detail').open) {
    if (typing) return;
    if (event.key === 'ArrowLeft') { event.preventDefault(); step(-1); }
    else if (event.key === 'ArrowRight') { event.preventDefault(); step(1); }
    else if (event.key === ' ' && detailAsset?.kind === 'Sounds') { event.preventDefault(); toggleSound(detailAsset); }
  } else if (event.key === '/' && !typing) { event.preventDefault(); $('#search').focus(); $('#search').select(); }
  else if (event.key === 'Escape' && document.activeElement === $('#search')) { $('#search').value = ''; render(); $('#search').blur(); }
});
let dragDepth = 0;
const hasFiles = event => [...(event.dataTransfer?.types || [])].includes('Files');
document.addEventListener('dragenter', event => { if (hasFiles(event)) { dragDepth++; $('#drop-overlay').hidden = false; } });
document.addEventListener('dragleave', () => { if (--dragDepth <= 0) { dragDepth = 0; $('#drop-overlay').hidden = true; } });
document.addEventListener('dragover', event => event.preventDefault());
document.addEventListener('drop', event => { event.preventDefault(); dragDepth = 0; $('#drop-overlay').hidden = true; if (event.dataTransfer.files.length) importFiles(event.dataTransfer.files); });
render();
if (import.meta.env.DEV) loadLocal(true);
else $('#local-load').hidden = true;

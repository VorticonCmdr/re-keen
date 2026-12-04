// Web shell for the Rust/wasm Commander Keen 1 core.
//
// The core owns the game; this page only:
//  - finds the game files (the dev server, files the player picked earlier,
//    or a file picker / drop zone) and hands them to the core;
//  - drives a fixed 60 Hz timestep from requestAnimationFrame and presents the
//    core's picture (whole-pixel or fitted scaling, 4:3 or square pixels,
//    optional widescreen and smooth motion);
//  - turns keyboard (rebindable), gamepad and touch input into the core's
//    input bitfield and typed keys;
//  - plays the core's audio, starting on the first key press or tap;
//  - keeps saved games, high scores, level packs and settings in the browser.

import init, { WebGame } from '../game-web/pkg/game_web.js';
import { loadSettings, saveSettings, ACTIONS, DEFAULT_BINDINGS, keyLabel, extraColumns, displayScale } from './game-settings.js';
import { Input, setupTouch, GAMEPAD_HELP } from './game-input.js';
import * as store from './game-store.js';

const TICK_MS = 1000 / 60;   // fixed simulation rate
const MAX_STEPS = 8;         // clamp catch-up after a stall
const HEIGHT = 200;
const BORDER = 8;            // EGA overscan border, in game pixels
const FILE_PREFIX = 'keen1-file:';

const LEVELS = Array.from({ length: 16 }, (_, i) => `LEVEL${String(i + 1).padStart(2, '0')}.CK1`);
const SAVES = Array.from({ length: 9 }, (_, i) => `SAVED${i + 1}.CK1`);
const REQUIRED = ['EGAHEAD.CK1', 'EGALATCH.CK1', 'EGASPRIT.CK1', 'KEEN1.EXE', 'SOUNDS.CK1', 'LEVEL80.CK1', ...LEVELS];
const OPTIONAL = ['LEVEL81.CK1', 'LEVEL90.CK1', 'STORYTXT.CK1', 'HELPTEXT.CK1', 'ENDTEXT.CK1', 'PREVIEWS.CK1',
  'PREVIEW2.CK1', 'PREVIEW3.CK1', 'FINALE.CK1', 'SCORES.CK1', ...SAVES];
const KNOWN = new Set([...REQUIRED, ...OPTIONAL]);

const $ = (id) => document.getElementById(id);
const canvas = $('screen');
const ctx = canvas.getContext('2d');
const stage = $('stage');

const settings = loadSettings();
let wasm = null;
let game = null;
let input = null;
let baseFiles = new Map();   // the original files
let pack = null;             // { name, files } replacing levels
let playtest = null;         // { name, bytes, files } from the editor
let running = false;
const holds = new Set();     // reasons the game is paused: 'blur', 'dialog'
let extra = 0;               // widescreen columns per side
let image = null;
let accumulator = 0;
let last = performance.now();

// --- start-up ------------------------------------------------------------------

async function main() {
  wasm = await init();
  game = new WebGame();
  input = new Input(game, settings.bindings);
  setupTouch($('touch'), input, $('touch-text'));
  wireUi();
  applySettings();
  requestAnimationFrame(loop);

  if (new URLSearchParams(location.search).has('playtest')) {
    playtest = await store.getPlaytest().catch(() => null);
  }
  pack = await store.getPack().catch(() => null);
  const found = await findFiles();
  if (found.files) await start(found.files);
  else showPicker(found.problem);
}

/** Look for a complete set of game files: dev server, then the browser's copy, then the editor's. */
async function findFiles() {
  showLoading('Looking for the game files…', 0);
  let partial = null;
  for (const source of [fromDevServer, () => store.getGameFiles().catch(() => null), async () => playtest?.files]) {
    const files = await source();
    if (!files?.size) continue;
    if (!missing(files).length) return { files };
    partial ??= files;
  }
  return { problem: partial ? describeProblem(partial) : '' };
}

/** The original files from the Vite dev server's local-game endpoint (development only). */
async function fromDevServer() {
  const base = import.meta.env.BASE_URL;
  let names;
  try {
    const listing = await fetch(`${base}__local_game/`);
    if (!listing.ok || !listing.headers.get('content-type')?.includes('application/json')) return null;
    names = (await listing.json()).filter((n) => KNOWN.has(n.toUpperCase()));
  } catch {
    return null;
  }
  let done = 0;
  const entries = await Promise.all(names.map(async (name) => {
    const res = await fetch(`${base}__local_game/${encodeURIComponent(name)}`);
    if (!res.ok) throw new Error(`could not read ${name}`);
    const bytes = new Uint8Array(await res.arrayBuffer());
    done += 1;
    showLoading(`Loading game files… ${done} of ${names.length}`, done / names.length);
    return [name.toUpperCase(), bytes];
  }));
  return new Map(entries);
}

const missing = (files) => REQUIRED.filter((n) => !files.has(n));

/** Explain what is wrong with an incomplete set of files. */
function describeProblem(files) {
  const names = [...files.keys()];
  const other = names.find((n) => /^KEEN[2-9]\.EXE$|\.CK[2-9]$/.test(n));
  if (!files.has('KEEN1.EXE') && other) {
    return `These look like files from another Keen episode (${other}). This page plays episode 1, “Marooned on Mars”.`;
  }
  const gone = missing(files);
  const shown = gone.length > 6 ? `${gone.slice(0, 6).join(', ')} and ${gone.length - 6} more` : gone.join(', ');
  return `Some game files are missing: ${shown}.\nChoose the folder with all of Keen 1's files.`;
}

/** Hand the files to the core and show the title screen (or the play-tested level). */
async function start(files) {
  baseFiles = files;
  showLoading('Starting the game…', 1);
  for (const [name, bytes] of effectiveFiles()) game.load_file(name, bytes);
  try {
    game.title();
  } catch (err) {
    showPicker(`The game files could not be read: ${err?.message ?? err}\nChoose an unmodified copy of Keen 1 (version 1.31).`);
    return;
  }
  running = true;
  input.enabled = !holds.size;
  hidePanels();
  for (const id of ['open-saves', 'open-pack']) $(id).disabled = false;
  if (playtest) startPlaytest();
}

/** The originals, then saves and scores the game wrote, the level pack and the play-tested level. */
function effectiveFiles() {
  const files = new Map(baseFiles);
  for (let i = 0; i < localStorage.length; i += 1) {
    const key = localStorage.key(i);
    if (!key?.startsWith(FILE_PREFIX)) continue;
    try {
      files.set(key.slice(FILE_PREFIX.length), fromBase64(localStorage.getItem(key)));
    } catch { /* skip a damaged entry */ }
  }
  if (pack) for (const [name, bytes] of pack.files) files.set(name, bytes);
  if (playtest) files.set(playtest.name, playtest.bytes);
  return files;
}

/** Take files the player picked or dropped as the game files. */
async function useFiles(entries) {
  const all = new Map(entries.map(([n, b]) => [n.toUpperCase(), b]));
  const files = new Map([...all].filter(([n]) => KNOWN.has(n)));
  if (missing(files).length) {
    showPicker(entries.length ? describeProblem(all) : 'No files were chosen.');
    return;
  }
  try {
    await store.setGameFiles(files);
  } catch {
    setStatus('The browser could not keep the files, so you will be asked again next time.');
  }
  if (running) {
    location.reload();
    return;
  }
  await start(files);
}

// --- play-testing a level from the editor ---------------------------------------

const playtestLevel = () => Number(playtest?.name.match(/^LEVEL(\d\d)\.CK1$/)?.[1] ?? 0);

function startPlaytest() {
  const n = playtestLevel();
  $('playtest-banner').hidden = false;
  $('playtest-banner').textContent = `Play-testing ${playtest.name} from the editor`;
  $('restart-level').hidden = !(n >= 1 && n <= 16);
  try {
    game.begin(); // a new game on the (possibly custom) map
    if (n >= 1 && n <= 16) game.warp(n);
  } catch (err) {
    setStatus(`The play-tested level could not start: ${err?.message ?? err}`);
  }
}

/** Back on the map after dying or finishing: play the level again. */
function keepPlaytesting() {
  const n = playtestLevel();
  if (!(n >= 1 && n <= 16)) return;
  try {
    if (game.game_over()) {
      game.begin();
      game.warp(n);
    } else if (game.on_map()) {
      game.warp(n);
    }
  } catch { /* leave the player on the map */ }
}

// --- the loop --------------------------------------------------------------------

function loop(now) {
  const elapsed = now - last;
  last = now;
  if (running && !holds.size) {
    accumulator += elapsed;
    let steps = 0;
    while (accumulator >= TICK_MS && steps < MAX_STEPS) {
      game.tick(input.bits());
      accumulator -= TICK_MS;
      steps += 1;
      if (game.quit_requested()) {
        // "Quit to DOS": there is no DOS here, so start over at the title.
        game.title();
        input.clear();
      }
      if (playtest) keepPlaytesting();
    }
    if (accumulator > TICK_MS * MAX_STEPS) accumulator = 0; // drop a long stall
    storeWrites();
  } else if (holds.has('blur') && !holds.has('dialog') && gamepadPressed()) {
    resume('blur');
  }
  if (running) draw();
  requestAnimationFrame(loop);
}

function draw() {
  const smooth = settings.smooth && !holds.size;
  const width = game.present(extra, smooth, smooth ? accumulator / TICK_MS : 0);
  if (width !== canvas.width || !image) {
    canvas.width = width;
    image = ctx.createImageData(width, HEIGHT);
    layout();
  }
  image.data.set(new Uint8ClampedArray(wasm.memory.buffer, game.frame_ptr(), width * HEIGHT * 4));
  ctx.putImageData(image, 0, 0);
  canvas.style.borderColor = game.border_css();
  updateStatus();
}

function gamepadPressed() {
  const pads = navigator.getGamepads ? [...navigator.getGamepads()].filter(Boolean) : [];
  return pads.some((p) => p.buttons.some((b) => b.pressed));
}

let lastStatus = '';
function updateStatus() {
  let text = '';
  const keys = (action) => [...new Set(settings.bindings[action].map((c) => keyLabel(c).replace(/^(Left|Right) /, '')))].join('/') || 'unbound';
  if (game.on_title() || game.on_menu()) {
    text = 'Arrows choose, Space or Enter selects, F1 help, Esc quits.';
  } else if (game.on_viewer()) {
    text = 'Arrows and Page Up/Down scroll, Esc returns.';
  } else if (game.on_map()) {
    text = `World map · Parts ${game.parts()}/4 · ${game.levels_done()}/16 levels — ${keys('jump')} enters a level, F5 saves, F1 help, Esc quits.`;
  } else if (game.current_level() > 0) {
    text = `Level ${game.current_level()} — ${keys('jump')} jumps, ${keys('pogo')} pogo, ${keys('fire')} fires, ${keys('status')} status.`;
  }
  if (text !== lastStatus) setStatus(lastStatus = text);
}

function setStatus(text) {
  $('status').textContent = text;
}

// Files the game writes (SCORES.CK1, SAVEDn.CK1) live in localStorage.
function storeWrites() {
  const n = game.take_writes();
  for (let i = 0; i < n; i += 1) {
    const name = game.write_name(i);
    try {
      localStorage.setItem(FILE_PREFIX + name, toBase64(game.write_bytes(i)));
    } catch (err) {
      console.error('could not store', name, err);
      setStatus(`The browser could not keep ${name}. Export your saves to be safe.`);
    }
  }
}

// --- display ------------------------------------------------------------------------

/** Size the canvas: whole-pixel or fitted scaling, 4:3 or square pixels. */
function layout() {
  const { sx, sy } = displayScale(canvas.width + 2 * BORDER, HEIGHT + 2 * BORDER, stage.clientWidth, stage.clientHeight, settings.scaling, settings.aspect);
  canvas.style.width = `${canvas.width * sx}px`;
  canvas.style.height = `${HEIGHT * sy}px`;
  canvas.style.borderWidth = `${BORDER * sy}px ${BORDER * sx}px`;
}

/** Widescreen columns for the current setting and window shape. */
function updateExtra() {
  const ratios = { off: 0, '16:10': 16 / 10, '16:9': 16 / 9 };
  const ratio = settings.widescreen === 'fill' ? stage.clientWidth / Math.max(1, stage.clientHeight) : ratios[settings.widescreen];
  extra = game ? extraColumns(ratio, settings.aspect, game.max_extra()) : 0;
  // Let creatures in the wider view move too (a change from the original).
  game?.set_wake_extra(settings.wideWake ? extra : 0);
  image = null; // re-layout on the next frame
}

function applySettings() {
  saveSettings(settings);
  input?.setBindings(settings.bindings);
  updateExtra();
  const coarse = matchMedia('(pointer: coarse)').matches;
  $('touch').hidden = !(settings.touch === 'on' || (settings.touch === 'auto' && coarse));
  if (audio) {
    audio.gain.gain.value = settings.volume;
    if (!settings.sound) stopAudio();
  }
}

new ResizeObserver(() => updateExtra()).observe(stage);

async function toggleFullscreen() {
  try {
    if (document.fullscreenElement) await document.exitFullscreen();
    else await stage.requestFullscreen({ navigationUI: 'hide' });
  } catch (err) {
    setStatus(`Full screen is unavailable: ${err?.message ?? err}`);
  }
}

// --- pausing --------------------------------------------------------------------------

function pause(reason) {
  holds.add(reason);
  input.clear();
  input.enabled = false;
  if (reason === 'blur' && running) $('paused').hidden = false;
  audio?.context.suspend();
}

function resume(reason) {
  holds.delete(reason);
  if (reason === 'blur') $('paused').hidden = true;
  if (holds.size) return;
  input.enabled = running;
  accumulator = 0;
  last = performance.now();
  audio?.context.resume();
}

function lostFocus() {
  input?.clear();
  if (settings.pauseOnBlur && running && !holds.has('blur')) pause('blur');
}

// --- audio -------------------------------------------------------------------------------

let audio = null;          // { context, gain, timer }
let audioStarting = false;

async function ensureAudio() {
  if (audio || audioStarting || !settings.sound || !running) return;
  audioStarting = true;
  try {
    audio = await startAudio();
    if (holds.size) audio.context.suspend();
  } catch (err) {
    console.error('Audio failed:', err);
    setStatus(`Sound unavailable: ${err?.message ?? err}`);
  } finally {
    audioStarting = false;
  }
}

function stopAudio() {
  if (!audio) return;
  clearInterval(audio.timer);
  audio.context.close();
  audio = null;
}

async function startAudio() {
  const context = new AudioContext();
  if (context.state === 'suspended') await context.resume();
  const rate = context.sampleRate;
  const gain = context.createGain();
  gain.gain.value = settings.volume;
  gain.connect(context.destination);
  const AHEAD = 0.08 * rate; // samples kept queued ahead of playback

  // Preferred path: an AudioWorklet plays the blocks. It needs a secure
  // context (https or localhost), so it is unavailable over plain HTTP on a
  // LAN address.
  if (context.audioWorklet && window.isSecureContext) {
    await context.audioWorklet.addModule(new URL('./game-audio-worklet.js', import.meta.url));
    const node = new AudioWorkletNode(context, 'game-audio', { outputChannelCount: [1] });
    node.connect(gain);
    let produced = context.currentTime * rate;
    const feed = () => {
      const played = context.currentTime * rate;
      if (produced < played) produced = played; // after an underrun
      while (produced - played < AHEAD) {
        const block = game.fill_audio(512, rate);
        node.port.postMessage(block, [block.buffer]);
        produced += 512;
      }
    };
    feed();
    return { context, gain, timer: setInterval(feed, 10) };
  }

  // Fallback (works over LAN HTTP): schedule short buffers back to back. The
  // core keeps the audio phase across calls, so the blocks join seamlessly.
  const BLOCK = 2048;
  let nextTime = context.currentTime + 0.05;
  const schedule = () => {
    if (nextTime < context.currentTime) nextTime = context.currentTime + 0.02;
    while (nextTime < context.currentTime + 0.15) {
      const samples = game.fill_audio(BLOCK, rate);
      const buffer = context.createBuffer(1, BLOCK, rate);
      buffer.copyToChannel(samples, 0);
      const source = context.createBufferSource();
      source.buffer = buffer;
      source.connect(gain);
      source.start(nextTime);
      nextTime += BLOCK / rate;
    }
  };
  schedule();
  return { context, gain, timer: setInterval(schedule, 30) };
}

// --- overlay panels ------------------------------------------------------------------------

function hidePanels() {
  for (const id of ['loading', 'picker', 'drop-hint']) $(id).hidden = true;
}

function showLoading(text, fraction) {
  hidePanels();
  $('loading').hidden = false;
  $('loading-text').textContent = text;
  $('loading-bar').value = fraction;
}

function showPicker(problem = '') {
  hidePanels();
  $('picker').hidden = false;
  $('picker-error').hidden = !problem;
  $('picker-error').textContent = problem;
  setStatus('');
}

// --- saved games ------------------------------------------------------------------------------

/** A save slot's bytes: what the game wrote here, else the original folder's. */
function saveBytes(name) {
  const stored = localStorage.getItem(FILE_PREFIX + name);
  if (stored) {
    try { return fromBase64(stored); } catch { /* fall through */ }
  }
  return baseFiles.get(name) ?? null;
}

let previewer = null;
/** Draw what a saved game looks like (Keen on the map) into `target`. */
function drawPreview(bytes, target) {
  if (!previewer) {
    previewer = new WebGame();
    for (const [name, data] of effectiveFiles()) previewer.load_file(name, data);
  }
  previewer.load_save(bytes);
  previewer.tick(0);
  const width = previewer.present(0, false, 0);
  const pixels = new Uint8ClampedArray(wasm.memory.buffer, previewer.frame_ptr(), width * HEIGHT * 4);
  target.width = width;
  target.height = HEIGHT;
  target.getContext('2d').putImageData(new ImageData(new Uint8ClampedArray(pixels), width, HEIGHT), 0, 0);
}

function renderSaves() {
  const list = $('slots');
  list.replaceChildren();
  for (const [i, name] of SAVES.entries()) {
    const bytes = saveBytes(name);
    const info = store.describeSave(bytes);
    const li = document.createElement('li');
    const thumb = document.createElement('canvas');
    const meta = document.createElement('div');
    meta.className = 'meta';
    const actions = document.createElement('div');
    actions.className = 'slot-actions';
    if (info) {
      try { drawPreview(bytes, thumb); } catch { /* leave the thumbnail black */ }
      const title = document.createElement('strong');
      title.textContent = `Slot ${i + 1}`;
      meta.append(title, `${info.levels}/16 levels · ${info.parts}/4 ship parts · score ${info.score}`,
        document.createElement('br'),
        `${info.lives} ${info.lives === 1 ? 'life' : 'lives'} left · ${info.ammo} shots${info.pogo ? ' · pogo stick' : ''}`);
      actions.append(
        button('Load', () => {
          try {
            game.load_save(bytes);
            $('saves').close();
          } catch (err) { setStatus(`Could not load slot ${i + 1}: ${err?.message ?? err}`); }
        }),
        button('Export', () => store.download(name, bytes)),
      );
    } else {
      meta.className = 'meta empty';
      meta.textContent = `Slot ${i + 1} · empty`;
    }
    actions.append(button('Import…', () => importSaves(i + 1)));
    li.append(thumb, meta, actions);
    list.append(li);
  }
}

function button(label, onClick) {
  const b = document.createElement('button');
  b.type = 'button';
  b.textContent = label;
  b.addEventListener('click', onClick);
  return b;
}

let importSlot = 0;
function importSaves(slot = 0) {
  importSlot = slot;
  $('saves-input').click();
}

/** Store saved games: SAVEDn.CK1 goes to slot n; a single file can go to a chosen slot. */
function addSaves(entries, slot = 0) {
  const saves = entries.filter(([, b]) => store.describeSave(b));
  let count = 0;
  for (const [name, bytes] of saves) {
    const n = slot && saves.length === 1 ? slot : Number(name.toUpperCase().match(/^SAVED(\d)\.CK1$/)?.[1] ?? 0);
    if (!n) continue;
    const file = `SAVED${n}.CK1`;
    try {
      localStorage.setItem(FILE_PREFIX + file, toBase64(bytes));
    } catch {
      setStatus('The browser could not store the saved game.');
      return count;
    }
    game.load_file(file, bytes);
    count += 1;
  }
  setStatus(count
    ? `Imported ${count} saved ${count === 1 ? 'game' : 'games'}.`
    : 'No saved games found. Keen 1 saves are SAVED1.CK1 to SAVED9.CK1; to use another name, import it into a slot.');
  if ($('saves').open) renderSaves();
  return count;
}

// --- level packs ---------------------------------------------------------------------------------

function renderPack() {
  const state = $('pack-state');
  if (pack) {
    const names = [...pack.files.keys()].sort().map((n) => n.replace('.CK1', '')).join(', ');
    state.textContent = `Active: ${pack.name} (${names}).`;
  } else {
    state.textContent = 'No level pack: playing the original levels.';
  }
  $('remove-pack').disabled = !pack;
}

async function usePack(name, entries) {
  const levels = store.packLevels(entries);
  if (!levels.size) {
    setStatus('No levels found. A level pack holds files named LEVEL01.CK1 to LEVEL16.CK1 (LEVEL80.CK1 is the map).');
    return;
  }
  try {
    await store.setPack(name, levels);
  } catch (err) {
    setStatus(`The browser could not keep the level pack: ${err?.message ?? err}`);
    return;
  }
  location.reload(); // start fresh with the new levels
}

// --- user interface ---------------------------------------------------------------------------------

function wireUi() {
  const inDialog = (e) => !!e.target.closest?.('dialog');
  window.addEventListener('keydown', (e) => {
    if (e.target === $('touch-text')) return;
    if (input.capture) {
      input.key(e, true);
      return;
    }
    if (holds.has('blur') && !holds.has('dialog')) {
      e.preventDefault();
      resume('blur');
      return;
    }
    ensureAudio();
    if (inDialog(e)) return;
    input.key(e, true);
  });
  window.addEventListener('keyup', (e) => {
    if (e.target === $('touch-text') || inDialog(e)) return;
    input.key(e, false);
  });
  document.addEventListener('pointerdown', () => ensureAudio(), true);
  stage.addEventListener('pointerdown', () => { if (holds.has('blur')) resume('blur'); });
  window.addEventListener('blur', lostFocus);
  document.addEventListener('visibilitychange', () => { if (document.hidden) lostFocus(); });

  // Picking and dropping files.
  $('pick-folder').addEventListener('click', () => $('folder-input').click());
  $('pick-files').addEventListener('click', () => $('files-input').click());
  for (const id of ['folder-input', 'files-input']) {
    $(id).addEventListener('change', async (e) => {
      const entries = await store.readFileList(e.target.files).catch((err) => { showPicker(err.message); return null; });
      e.target.value = '';
      if (entries) await useFiles(entries);
    });
  }
  let dragDepth = 0;
  document.addEventListener('dragenter', (e) => {
    if (![...e.dataTransfer.types].includes('Files')) return;
    dragDepth += 1;
    $('drop-hint').hidden = false;
  });
  document.addEventListener('dragleave', () => {
    dragDepth = Math.max(0, dragDepth - 1);
    if (!dragDepth) $('drop-hint').hidden = true;
  });
  document.addEventListener('dragover', (e) => e.preventDefault());
  document.addEventListener('drop', async (e) => {
    e.preventDefault();
    dragDepth = 0;
    $('drop-hint').hidden = true;
    let entries;
    try {
      entries = await store.readDrop(e.dataTransfer);
    } catch (err) {
      setStatus(`Could not read the dropped files: ${err?.message ?? err}`);
      return;
    }
    await handleDrop(entries);
  });

  // Settings.
  const form = $('settings').querySelector('form');
  $('open-settings').addEventListener('click', () => {
    for (const el of form.elements) {
      if (!el.name || !(el.name in settings)) continue;
      if (el.type === 'checkbox') el.checked = settings[el.name];
      else el.value = settings[el.name];
    }
    renderBindings();
    openDialog('settings');
  });
  form.addEventListener('input', (e) => {
    const el = e.target;
    if (!el.name || !(el.name in settings)) return;
    settings[el.name] = el.type === 'checkbox' ? el.checked : el.type === 'range' ? Number(el.value) : el.value;
    applySettings();
  });
  $('reset-bindings').addEventListener('click', () => {
    settings.bindings = structuredClone(DEFAULT_BINDINGS);
    applySettings();
    renderBindings();
  });
  const help = $('pad-help');
  for (const [control, action] of GAMEPAD_HELP) {
    const row = help.insertRow();
    row.insertCell().textContent = control;
    row.insertCell().textContent = action;
  }

  // Saves and packs.
  $('open-saves').addEventListener('click', () => { renderSaves(); openDialog('saves'); });
  $('import-saves').addEventListener('click', () => importSaves(0));
  $('export-saves').addEventListener('click', () => {
    const entries = SAVES.map((n) => [n, saveBytes(n)]).filter(([, b]) => b);
    if (entries.length) store.download('keen1-saves.zip', store.writeZip(entries), 'application/zip');
    else setStatus('There are no saved games to export yet.');
  });
  $('saves-input').addEventListener('change', async (e) => {
    const entries = await store.readFileList(e.target.files).catch(() => []);
    e.target.value = '';
    addSaves(entries, importSlot);
  });
  $('open-pack').addEventListener('click', () => { renderPack(); openDialog('pack'); });
  $('load-pack').addEventListener('click', () => $('pack-input').click());
  $('remove-pack').addEventListener('click', async () => {
    await store.clearPack().catch(() => {});
    location.reload();
  });
  $('pack-input').addEventListener('change', async (e) => {
    const files = [...e.target.files];
    const entries = await store.readFileList(files).catch((err) => { setStatus(err.message); return []; });
    e.target.value = '';
    const name = files.length === 1 ? files[0].name : `${store.packLevels(entries).size} levels`;
    await usePack(name, entries);
  });

  $('restart-level').addEventListener('click', (e) => {
    e.currentTarget.blur();
    try {
      game.begin();
      game.warp(playtestLevel());
    } catch (err) { setStatus(`Could not restart: ${err?.message ?? err}`); }
    input.clear();
  });
  $('fullscreen').addEventListener('click', (e) => { e.currentTarget.blur(); toggleFullscreen(); });
  canvas.addEventListener('dblclick', toggleFullscreen);

  for (const id of ['settings', 'saves', 'pack']) {
    $(id).addEventListener('close', () => {
      input.capture = null;
      resume('dialog');
    });
  }
}

function openDialog(id) {
  pause('dialog');
  $(id).showModal();
}

/** Something was dropped on the page: game files, a level pack or saved games. */
async function handleDrop(entries) {
  const names = new Set(entries.map(([n]) => n.toUpperCase()));
  const isGame = ['EGAHEAD.CK1', 'KEEN1.EXE'].some((n) => names.has(n));
  if (!running || isGame) {
    await useFiles(entries);
  } else if (entries.some(([n]) => store.isPackLevel(n))) {
    await usePack(entries.length === 1 ? entries[0][0] : `${store.packLevels(entries).size} dropped levels`, entries);
  } else if (entries.some(([n]) => /^SAVED\d\.CK1$/i.test(n))) {
    addSaves(entries);
  } else {
    setStatus('Drop Keen 1 game files, LEVELnn.CK1 files (a level pack) or SAVEDn.CK1 files.');
  }
}

function renderBindings() {
  const table = $('bindings');
  table.replaceChildren();
  for (const [action, label] of ACTIONS) {
    const row = table.insertRow();
    row.insertCell().textContent = label;
    const cell = row.insertCell();
    for (const code of settings.bindings[action]) {
      const chip = document.createElement('span');
      chip.className = 'chip';
      chip.append(keyLabel(code));
      const remove = button('×', () => {
        settings.bindings[action] = settings.bindings[action].filter((c) => c !== code);
        applySettings();
        renderBindings();
      });
      remove.setAttribute('aria-label', `Remove ${keyLabel(code)}`);
      chip.append(remove);
      cell.append(chip);
    }
    const add = button('+ key', () => {
      add.textContent = 'Press a key…';
      add.classList.add('listening');
      input.capture = (code) => {
        input.capture = null;
        if (code !== 'Escape') {
          // A key does one thing: take it away from other actions.
          for (const [other] of ACTIONS) settings.bindings[other] = settings.bindings[other].filter((c) => c !== code);
          settings.bindings[action] = [...settings.bindings[action], code];
          applySettings();
        }
        renderBindings();
      };
    });
    add.className = 'add-key';
    cell.append(add);
  }
  input.pollGamepad();
  $('pad-name').textContent = input.padName ? `(${input.padName.replace(/\s*\(.*\)$/, '')})` : '(none connected: press a button)';
}

// --- helpers -------------------------------------------------------------------------------------------

function toBase64(bytes) {
  let s = '';
  for (const b of bytes) s += String.fromCharCode(b);
  return btoa(s);
}

function fromBase64(text) {
  return Uint8Array.from(atob(text), (c) => c.charCodeAt(0));
}

main().catch((err) => {
  console.error(err);
  showPicker(`The game could not start: ${err?.message ?? err}`);
});

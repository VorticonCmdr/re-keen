// Web shell for the Rust/wasm Commander Keen 1 core.
//
// Responsibilities kept deliberately thin (the core owns the game):
//  - load the wasm module built by `wasm-pack build game-web --target web`;
//  - drive a fixed-timestep loop from requestAnimationFrame;
//  - blit the core's RGBA framebuffer to a canvas with putImageData;
//  - gather keyboard input into the shared bitfield;
//  - pull audio samples from the core and feed them to an AudioWorklet.

import init, { WebGame } from '../game-web/pkg/game_web.js';

const WIDTH = 320;
const HEIGHT = 200;
const TICK_HZ = 60;              // fixed simulation rate
const TICK_MS = 1000 / TICK_HZ;
const MAX_STEPS = 8;             // clamp catch-up after a stall

// Input bits must match game_core::input.
const KEYS = {
  ArrowLeft: 1 << 0,
  ArrowRight: 1 << 1,
  ArrowUp: 1 << 2,
  ArrowDown: 1 << 3,
  // The original layout: Ctrl jumps, Alt is the pogo, both together fire,
  // Space shows the status screen. Z/X/C are alternatives for laptops.
  ControlLeft: 1 << 4,
  ControlRight: 1 << 4,
  KeyZ: 1 << 4,
  AltLeft: 1 << 7,
  AltRight: 1 << 7,
  KeyX: 1 << 7,
  KeyC: 1 << 5,         // fire (jump + pogo)
  Space: 1 << 6,        // status screen
  Enter: 1 << 6,
};

async function main() {
  const status = document.getElementById('status');
  const canvas = document.getElementById('screen');
  const ctx = canvas.getContext('2d');

  const wasm = await init();          // resolves to exports, including `memory`
  const game = new WebGame();

  // Load the real tiles + LEVEL01 and start playing. Falls back to the step-1
  // test pattern if the files are unavailable (e.g. a production build without
  // the dev-server loader). Done before the framebuffer view is taken, since
  // decoding grows wasm memory.
  let playing = false;
  let loadError = '';
  try {
    await loadLevel(game);
    playing = true;
  } catch (err) {
    loadError = err?.message ?? String(err);
    console.warn('Level load failed; showing the test pattern instead:', err);
  }

  const image = ctx.createImageData(WIDTH, HEIGHT);
  const frameBytes = WIDTH * HEIGHT * 4;

  // A view onto the RGBA buffer inside wasm memory. Rebuilt if the backing
  // ArrayBuffer is ever detached (e.g. wasm memory growth).
  let frame = new Uint8ClampedArray(wasm.memory.buffer, game.frame_ptr(), frameBytes);
  const freshFrame = () => {
    if (frame.byteLength === 0) {
      frame = new Uint8ClampedArray(wasm.memory.buffer, game.frame_ptr(), frameBytes);
    }
    return frame;
  };

  let lastBorder = '';
  // --- input -------------------------------------------------------------
  let input = 0;
  const onKey = (down) => (e) => {
    const bit = KEYS[e.code];
    if (bit === undefined) return;
    input = down ? input | bit : input & ~bit;
    e.preventDefault();
  };
  window.addEventListener('keydown', onKey(true));
  window.addEventListener('keyup', onKey(false));
  // Enter restarts when over/won; S saves, L loads (92-byte Keen save format,
  // kept in localStorage as base64).
  const SAVE_KEY = 'keen1-save';
  window.addEventListener('keydown', (e) => {
    if (!playing) return;
    if (e.code === 'Enter' && (game.game_over() || game.won())) {
      try { game.restart(); input = 0; } catch (err) { console.error('restart failed', err); }
    } else if (e.code === 'KeyS') {
      try {
        localStorage.setItem(SAVE_KEY, btoa(String.fromCharCode(...game.save())));
        console.log('game saved');
      } catch (err) { console.error('save failed', err); }
    } else if (e.code === 'KeyL') {
      const stored = localStorage.getItem(SAVE_KEY);
      if (stored) {
        try {
          game.load_save(Uint8Array.from(atob(stored), (c) => c.charCodeAt(0)));
          input = 0;
          console.log('game loaded');
        } catch (err) { console.error('load failed', err); }
      }
    }
  });

  // --- fixed-timestep loop ----------------------------------------------
  let accumulator = 0;
  let last = performance.now();
  const loop = (now) => {
    accumulator += now - last;
    last = now;
    let steps = 0;
    while (accumulator >= TICK_MS && steps < MAX_STEPS) {
      game.tick(input);
      accumulator -= TICK_MS;
      steps += 1;
    }
    if (accumulator > TICK_MS * MAX_STEPS) accumulator = 0; // drop a long stall
    image.data.set(freshFrame());
    ctx.putImageData(image, 0, 0);
    const border = game.border_css();
    if (border !== lastBorder) canvas.style.borderColor = lastBorder = border;
    if (playing) {
      if (game.on_title()) {
        status.textContent = 'Press Space to continue.';
      } else if (game.on_menu()) {
        status.textContent = 'Main menu — ↑/↓ choose, Space selects (New Game · Story · Help).';
      } else if (game.on_status()) {
        status.textContent = 'Status — press any key to continue.';
      } else if (game.on_keens_left()) {
        status.textContent = 'Keens left — press any key.';
      } else if (game.on_story()) {
        status.textContent = 'Story — press Space to return to the menu.';
      } else if (game.on_help()) {
        status.textContent = 'Help — press Space to return to the menu.';
      } else if (game.won()) {
        status.textContent = `You got all 4 ship parts and won! Score ${game.score()} — press Enter to play again.`;
      } else if (game.game_over()) {
        status.textContent = `Game over · Score ${game.score()} — press Enter to play again.`;
      } else if (game.on_map()) {
        status.textContent = `World map · Parts ${game.parts()}/4 · ${game.levels_done()}/16 levels · ${game.lives()} lives · Score ${game.score()} — arrows walk, Ctrl/Alt enters, Space status, S/L save/load.`;
      } else {
        const n = String(game.current_level()).padStart(2, '0');
        const pogo = game.has_pogo() ? (game.pogo_active() ? ' · POGO' : ' · pogo (Alt)') : '';
        status.textContent = `LEVEL${n} · ${game.lives()} lives · Parts ${game.parts()}/4 · Score ${game.score()} · Ammo ${game.ammo()}${pogo} — arrows move, Ctrl jumps, Alt pogo, Ctrl+Alt fires, Space status.`;
      }
    }
    requestAnimationFrame(loop);
  };
  requestAnimationFrame(loop);
  if (!playing) {
    status.textContent = `Test pattern${loadError ? ` (no game files: ${loadError})` : ''} — arrow keys move the box.`;
  }

  // --- audio (started on a user gesture) --------------------------------
  const audioButton = document.getElementById('audio');
  let audioContext = null;
  audioButton.addEventListener('click', async () => {
    if (audioContext) {
      clearInterval(audioContext._feedTimer);
      await audioContext.close();
      audioContext = null;
      audioButton.textContent = 'Enable sound';
      return;
    }
    try {
      audioContext = await startAudio(game);
      audioButton.textContent = 'Mute sound';
    } catch (err) {
      console.error('Audio failed:', err);
      status.textContent = `Sound unavailable: ${err?.message ?? err}`;
    }
  });
}

// Load EGAHEAD + EGALATCH (tiles) and LEVEL01 from the Vite dev server's
// local-game endpoint, hand the bytes to the core, and start the level.
async function loadLevel(game) {
  const base = import.meta.env.BASE_URL;
  const listing = await fetch(`${base}__local_game/`);
  if (!listing.ok || !listing.headers.get('content-type')?.includes('application/json')) {
    throw new Error('local files unavailable');
  }
  const names = await listing.json();
  const levels = Array.from({ length: 16 }, (_, i) => `LEVEL${String(i + 1).padStart(2, '0')}.CK1`);
  const wanted = ['EGAHEAD.CK1', 'EGALATCH.CK1', 'EGASPRIT.CK1', 'KEEN1.EXE', 'SOUNDS.CK1', 'LEVEL80.CK1', ...levels];
  for (const want of wanted) {
    const actual = names.find((n) => n.toUpperCase() === want);
    if (!actual) throw new Error(`missing ${want}`);
    const res = await fetch(`${base}__local_game/${encodeURIComponent(actual)}`);
    if (!res.ok) throw new Error(`could not read ${actual}`);
    game.load_file(want, new Uint8Array(await res.arrayBuffer()));
  }
  game.title(); // show the title screen; Space starts. Throws if decoding fails.
}

async function startAudio(game) {
  const context = new AudioContext();
  if (context.state === 'suspended') await context.resume();
  const sampleRate = context.sampleRate;

  // Preferred path: an AudioWorklet pulls sample blocks from the core. It needs
  // a secure context (https or localhost), so it is unavailable over plain HTTP
  // on a LAN address.
  if (context.audioWorklet && window.isSecureContext) {
    await context.audioWorklet.addModule(new URL('./game-audio-worklet.js', import.meta.url));
    const node = new AudioWorkletNode(context, 'game-audio', { outputChannelCount: [1] });
    node.connect(context.destination);
    const BLOCK = 2048;
    const feed = () => {
      const block = game.fill_audio(BLOCK, sampleRate); // fresh Float32Array
      node.port.postMessage(block, [block.buffer]);     // transfer ownership
    };
    feed();
    feed();                                             // prime two blocks
    context._feedTimer = setInterval(feed, (BLOCK / sampleRate) * 500);
    return context;
  }

  // Fallback (works over LAN HTTP): schedule short buffers back-to-back. The
  // core keeps audio phase across calls, so the blocks join seamlessly.
  const BLOCK = 4096;
  let nextTime = context.currentTime + 0.08;
  const schedule = () => {
    while (nextTime < context.currentTime + 0.25) {
      const block = game.fill_audio(BLOCK, sampleRate);
      const buffer = context.createBuffer(1, BLOCK, sampleRate);
      buffer.copyToChannel(block, 0);
      const source = context.createBufferSource();
      source.buffer = buffer;
      source.connect(context.destination);
      source.start(nextTime);
      nextTime += BLOCK / sampleRate;
    }
  };
  schedule();
  context._feedTimer = setInterval(schedule, 80);
  return context;
}

main().catch((err) => {
  console.error(err);
  const status = document.getElementById('status');
  if (status) status.textContent = `Failed to start: ${err}`;
});

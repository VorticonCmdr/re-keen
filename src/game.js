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
  Space: 1 << 4,
  ControlLeft: 1 << 5,
};

async function main() {
  const status = document.getElementById('status');
  const canvas = document.getElementById('screen');
  const ctx = canvas.getContext('2d');

  const wasm = await init();          // resolves to exports, including `memory`
  const game = new WebGame();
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
    requestAnimationFrame(loop);
  };
  requestAnimationFrame(loop);
  status.textContent = 'Running — click “Enable sound” for the test tone.';

  // --- audio (started on a user gesture) --------------------------------
  const audioButton = document.getElementById('audio');
  let audioContext = null;
  audioButton.addEventListener('click', async () => {
    if (audioContext) {
      await audioContext.close();
      audioContext = null;
      audioButton.textContent = 'Enable sound';
      return;
    }
    audioContext = await startAudio(game);
    audioButton.textContent = 'Mute sound';
  });
}

async function startAudio(game) {
  const context = new AudioContext();
  await context.audioWorklet.addModule(new URL('./game-audio-worklet.js', import.meta.url));
  const node = new AudioWorkletNode(context, 'game-audio', { outputChannelCount: [1] });
  node.connect(context.destination);

  const sampleRate = context.sampleRate;
  const BLOCK = 2048;
  const feed = () => {
    const block = game.fill_audio(BLOCK, sampleRate); // fresh Float32Array
    node.port.postMessage(block, [block.buffer]);     // transfer ownership
  };
  feed();
  feed();                                             // prime two blocks
  const ms = (BLOCK / sampleRate) * 1000;
  node.port._timer = setInterval(feed, ms * 0.5);     // keep the queue ahead
  return context;
}

main().catch((err) => {
  console.error(err);
  const status = document.getElementById('status');
  if (status) status.textContent = `Failed to start: ${err}`;
});

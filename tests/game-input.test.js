import test from 'node:test';
import assert from 'node:assert/strict';
import { Input } from '../src/game-input.js';
import { BITS, DEFAULT_BINDINGS } from '../src/game-settings.js';

function fakeGame() {
  const typed = [];
  return { typed, key_event: (name, down) => { if (down) typed.push(name); return false; } };
}

function pad(pressed = [], axes = [0, 0]) {
  const buttons = Array.from({ length: 17 }, (_, i) => ({ pressed: pressed.includes(i) }));
  Object.defineProperty(globalThis, 'navigator', { value: { getGamepads: () => [{ connected: true, id: 'Test pad', buttons, axes }] }, configurable: true });
}

test('gamepad buttons and stick map to the input bits', () => {
  const input = new Input(fakeGame(), DEFAULT_BINDINGS);
  input.enabled = true;
  pad([0, 2], [0.9, -0.1]); // A, X, stick right
  assert.equal(input.bits(), BITS.jump | BITS.fire | BITS.right);
  pad([1, 3, 13]); // B, Y, d-pad down
  assert.equal(input.bits(), BITS.pogo | BITS.status | BITS.down);
});

test('Start and Back type Escape and F1 once per press', () => {
  const game = fakeGame();
  const input = new Input(game, DEFAULT_BINDINGS);
  input.enabled = true;
  pad([9]); input.bits(); input.bits();
  pad([]); input.bits();
  pad([8]); input.bits();
  assert.deepEqual(game.typed, ['Escape', 'F1']);
});

test('a paused game ignores the gamepad', () => {
  const input = new Input(fakeGame(), DEFAULT_BINDINGS);
  input.enabled = false;
  pad([0]);
  assert.equal(input.bits(), 0);
});

test('rebound keys drive the bits', () => {
  const input = new Input(fakeGame(), { ...DEFAULT_BINDINGS, jump: ['KeyJ'] });
  input.enabled = true;
  pad([]);
  const ev = (code) => ({ code, key: code, preventDefault() {} });
  input.key(ev('KeyJ'), true);
  assert.equal(input.bits(), BITS.jump);
  input.key(ev('ControlLeft'), true);
  assert.equal(input.bits(), BITS.jump, 'Ctrl no longer jumps');
  input.key(ev('KeyJ'), false);
  assert.equal(input.bits(), 0);
});

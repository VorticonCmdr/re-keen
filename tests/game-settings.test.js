import test from 'node:test';
import assert from 'node:assert/strict';
import { extraColumns, displayScale, bindingBits, BITS, DEFAULT_BINDINGS } from '../src/game-settings.js';

test('widescreen adds columns for the chosen shape', () => {
  assert.equal(extraColumns(0, '4:3', 160), 0);
  assert.equal(extraColumns(16 / 10, '4:3', 160), 32);   // 384 x 200 tall pixels
  assert.equal(extraColumns(16 / 9, '4:3', 160), 53);
  assert.equal(extraColumns(16 / 10, 'square', 160), 0); // 320 x 200 is already 16:10
  assert.equal(extraColumns(4, '4:3', 160), 160, 'capped');
});

test('whole-pixel scaling picks the largest whole scale that fits', () => {
  assert.deepEqual(displayScale(336, 216, 1400, 900, 'integer', 'square'), { sx: 4, sy: 4 });
  assert.deepEqual(displayScale(336, 216, 1800, 1400, 'integer', '4:3'), { sx: 5, sy: 6 });
  assert.deepEqual(displayScale(336, 216, 100, 100, 'integer', '4:3'), { sx: 1, sy: 1 }, 'never below 1x');
  const fit = displayScale(336, 216, 1000, 1000, 'fit', '4:3');
  assert.ok(Math.abs(fit.sy / fit.sx - 1.2) < 1e-9);
  assert.ok(336 * fit.sx <= 1000 && 216 * fit.sy <= 1000 + 1e-9);
});

test('default keys give the original layout, with fire on its own key', () => {
  const bits = bindingBits(DEFAULT_BINDINGS);
  assert.equal(bits.get('ControlLeft'), BITS.jump);
  assert.equal(bits.get('AltLeft'), BITS.pogo);
  assert.equal(bits.get('KeyC'), BITS.fire);
  assert.equal(bits.get('Space'), BITS.status);
});

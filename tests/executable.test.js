import test from 'node:test';
import assert from 'node:assert/strict';
import { existsSync, readFileSync } from 'node:fs';
import { unpackPKLite, readMZ } from '../src/pklite.js';
import { findTextScreens, findTileInfo, readExecutable, describeTile } from '../src/executable.js';
import { createCatalog } from '../src/catalog.js';

// Builds a PKLite 1.05 "large" file around a hand-assembled bit stream.
function pack(bits, bytesAfterWord) {
  const header = new Uint8Array(0x90 + 0x60);
  header.set([0x4D, 0x5A]); header[8] = 9; header[0x1C] = 0x05; header[0x1D] = 0x21;
  header.set([...'PKLITE'].map(c => c.charCodeAt(0)), 0x1E);
  header[0x90 + 0x4E] = 0x16; // stub length: packed data begins 0x60 bytes after the header
  const word = parseInt([...bits.padEnd(16, '0')].reverse().join(''), 2);
  const file = Uint8Array.of(...header, word & 255, word >> 8, ...bytesAfterWord);
  const size = file.length; file[2] = size % 512; file[4] = Math.ceil(size / 512);
  return file;
}
test('PKLite literals, a back-reference and the end marker', () => {
  // literal A, literal B, copy length 4 (000) at offset high 0 (1) low 2, special (011100) + 0xFF
  const file = pack('0' + '0' + '1' + '000' + '1' + '1' + '011100', [65, 66, 2, 0xFF]);
  assert.equal(readMZ(file).version, '1.05');
  assert.deepEqual([...unpackPKLite(file).image], [65, 66, 65, 66, 65, 66]);
  assert.throws(() => unpackPKLite(pack('1' + '000' + '1', [9])), /back-reference/);
  assert.throws(() => unpackPKLite(pack('0', [])), /Truncated/);
});
test('Text screens are found by their BSAVE header', () => {
  const image = new Uint8Array(5000); image.set([0xFD, 0, 0xB8, 0, 0, 0xA0, 0x0F], 100); image[107] = 72; image[108] = 0x1E;
  const [screen] = findTextScreens(image);
  assert.equal(screen.offset, 107); assert.equal(screen.cells.length, 4000); assert.equal(screen.cells[0], 72);
  assert.deepEqual(findTextScreens(new Uint8Array(5000)), []);
});
test('Tile properties are located by structure, not by offset', () => {
  const count = 8, image = new Uint8Array(400), data = new DataView(image.buffer), base = 37;
  const set = (array, tile, value) => data.setInt16(base + (array * count + tile) * 2, value, true);
  for (let tile = 0; tile < count; tile++) set(0, tile, tile >= 4 ? 4 : 1);
  set(1, 2, 17); set(1, 3, -1); for (const side of [2, 3, 4, 5]) set(side, 1, 1); set(2, 5, 3);
  const info = findTileInfo(image, count);
  assert.equal(info.offset, base);
  assert.deepEqual(info.tiles[1], { id: 1, frames: 1, behaviour: 0, top: 1, right: 1, bottom: 1, left: 1 });
  assert.equal(describeTile(info.tiles[2]).behaviour, 'Exit'); assert.equal(describeTile(info.tiles[5]).surface, 'Ice');
  assert.equal(findTileInfo(new Uint8Array(400), count), null);
});
test('Original KEEN1.EXE unpacks and yields its screen and tile properties', { skip: !existsSync('game/KEEN1.EXE') }, () => {
  const bytes = new Uint8Array(readFileSync('game/KEEN1.EXE')), exe = readExecutable(bytes, 611);
  assert.ok(exe.image.length > bytes.length);
  assert.match(new TextDecoder('latin1').decode(exe.image), /Borland C\+\+/);
  assert.equal(exe.screens.length, 1);
  assert.equal(exe.tileInfo.tiles.length, 611);
  // The grey sky is open; the red ground and the level-1 joystick part behave as the game shows.
  const files = new Map(['EGAHEAD.CK1', 'EGALATCH.CK1', 'EGASPRIT.CK1', 'LEVEL01.CK1', 'KEEN1.EXE'].map(name => [name, new Uint8Array(readFileSync(`game/${name}`))]));
  const catalog = createCatalog(files), level = catalog.assets.find(a => a.kind === 'Maps'), tiles = catalog.tileInfo.tiles;
  assert.deepEqual(catalog.errors, []);
  const start = level.objects.indexOf(255);
  assert.equal(describeTile(tiles[level.tiles[start]]).solid, 'None');
  assert.ok(tiles[level.tiles[start + level.width * 2]].top);
  assert.equal(describeTile(tiles[221]).behaviour, 'Joystick');
  assert.match(catalog.assets.find(a => a.kind === 'Screens').text, /Commander Keen/);
});

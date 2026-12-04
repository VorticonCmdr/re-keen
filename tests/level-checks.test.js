import test from 'node:test';
import assert from 'node:assert/strict';
import { checkLevel } from '../src/level-checks.js';
import { blankLevel } from '../src/level-model.js';

// Synthetic tile info: 0 empty, 1 solid wall, 2 deadly, 3-6 doors (behaviour 2-5),
// 7 exit (17), 8-11 keycards (18-21).
const tile = (behaviour, solid = false) => ({ frames: 1, behaviour, top: +solid, right: +solid, bottom: +solid, left: +solid });
const tileInfo = [tile(0), tile(0, true), tile(1), tile(2), tile(3), tile(4), tile(5), tile(17), tile(18), tile(19), tile(20), tile(21)];
const WALL = 1, EXIT = 7, YELLOW_DOOR = 3, YELLOW_CARD = 8, RED_DOOR = 4;

function room(width = 8, height = 6) {
  const level = blankLevel(width, height, 0);
  for (let x = 0; x < width; x++) level.tiles[(height - 1) * width + x] = WALL;
  level.objects[1 * width + 1] = 255; // Keen at (1,1): cells (1,1) and (1,2) are free
  level.tiles[2 * width + 6] = EXIT;
  return level;
}
const put = (level, plane, x, y, value) => { level[plane][y * level.width + x] = value; };
const run = (level, name = 'LEVEL01.CK1', extra = {}) => checkLevel(level, { name, tileInfo, tileCount: tileInfo.length, ...extra });
const find = (notes, pattern) => notes.find(n => pattern.test(n.text));

test('A complete regular level passes', () => {
  const notes = run(room());
  assert.deepEqual(notes.map(n => n.kind), ['ok']);
});

test('Regular levels need an exit; other level numbers do not', () => {
  const level = room(); put(level, 'tiles', 6, 2, 0);
  assert.equal(find(run(level), /No exit door/).kind, 'error');
  assert.equal(find(run(level, 'LEVEL17.CK1'), /No exit door/), undefined);
});

test('Keen starts: none and several are errors, scenes need none', () => {
  const none = room(); none.objects.fill(0);
  assert.equal(find(run(none), /No Keen start/).kind, 'error');
  assert.equal(run(none, 'LEVEL90.CK1').some(n => n.kind !== 'ok'), false);
  const two = room(); put(two, 'objects', 3, 1, 255);
  const note = find(run(two), /2 Keen starts/);
  assert.equal(note.kind, 'error');
  assert.deepEqual(note.cells, [{ x: 1, y: 1 }, { x: 3, y: 1 }]);
});

test('Unknown object numbers are reported with their cells', () => {
  const level = room(); put(level, 'objects', 4, 2, 23);
  const note = find(run(level), /unknown number/);
  assert.equal(note.kind, 'warning'); assert.match(note.text, /23/); assert.deepEqual(note.cells, [{ x: 4, y: 2 }]);
});

test('Actors inside solid tiles, and Keen standing in a wall, are reported; ice launchers are not', () => {
  const level = room();
  put(level, 'tiles', 3, 3, WALL); put(level, 'objects', 3, 3, 1);      // Yorp in a wall
  put(level, 'tiles', 4, 3, WALL); put(level, 'objects', 4, 3, 6);      // ice launcher in a wall: normal
  put(level, 'tiles', 1, 2, WALL);                                      // under Keen's start
  const note = find(run(level), /inside a solid tile/);
  assert.deepEqual(note.cells, [{ x: 1, y: 1 }, { x: 3, y: 3 }]);
});

test('Keycards and doors must come in matching colours', () => {
  const level = room();
  put(level, 'tiles', 4, 3, YELLOW_DOOR); put(level, 'tiles', 4, 4, YELLOW_DOOR); put(level, 'tiles', 2, 3, YELLOW_CARD);
  assert.deepEqual(run(level).map(n => n.kind), ['ok']);
  put(level, 'tiles', 5, 3, RED_DOOR);
  const red = find(run(level), /Red door/);
  assert.equal(red.kind, 'error'); assert.deepEqual(red.cells, [{ x: 5, y: 3 }]);
  put(level, 'tiles', 4, 3, 0); put(level, 'tiles', 4, 4, 0);
  assert.equal(find(run(level), /Yellow keycard without/).kind, 'warning');
});

test('Without tile info, tile-based checks are skipped and the user is told why', () => {
  const level = room(); put(level, 'tiles', 6, 2, 0);
  const notes = checkLevel(level, { name: 'LEVEL01.CK1' });
  assert.equal(find(notes, /No exit/), undefined);
  assert.ok(find(notes, /KEEN1\.EXE/));
});

test('Tile numbers beyond the graphics are reported', () => {
  const level = room(); put(level, 'tiles', 2, 1, 999);
  assert.deepEqual(find(run(level), /tile numbers/).cells, [{ x: 2, y: 1 }]);
});

test('World map: entrances 1-16 missing or duplicated, odd codes', () => {
  const map = blankLevel(40, 10, 0);
  put(map, 'objects', 0, 0, 255);
  for (let n = 1; n <= 15; n++) put(map, 'objects', n * 2, 2, n);                 // 1-wide entrances 1-15
  // Level 16: a 2 x 2 building whose right column is a gate (bit 15), as in the original map.
  put(map, 'objects', 34, 5, 16); put(map, 'objects', 35, 5, 0x8010); put(map, 'objects', 34, 6, 16); put(map, 'objects', 35, 6, 0x8010);
  put(map, 'objects', 1, 8, 0x14); put(map, 'objects', 2, 8, 0x26);               // ship and a teleporter
  let notes = run(map, 'LEVEL80.CK1');
  assert.deepEqual(notes.map(n => n.kind), ['ok']);

  put(map, 'objects', 10, 2, 0);                                                  // remove level 5
  put(map, 'objects', 30, 8, 3);                                                  // second level 3 entrance
  put(map, 'objects', 3, 8, 23);                                                  // not a map code
  notes = run(map, 'LEVEL80.CK1');
  assert.match(find(notes, /No entrance/).text, /level 5:/);
  assert.deepEqual(find(notes, /more than one place/).cells, [{ x: 30, y: 8 }]);
  const odd = find(notes, /no level entrance/);
  assert.deepEqual(odd.cells, [{ x: 3, y: 8 }]); assert.match(odd.text, /LEVEL23\.CK1/);
  assert.equal(find(notes, /unknown number/), undefined);                          // map markers are not actors
});

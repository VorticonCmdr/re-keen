import test from 'node:test';
import assert from 'node:assert/strict';
import { deflateRawSync } from 'node:zlib';
import { writeZip, readZip, crc32, describeSave, packLevels, isPackLevel } from '../src/game-store.js';

test('a written zip reads back', async () => {
  const entries = [['LEVEL01.CK1', new Uint8Array([1, 2, 3])], ['LEVEL80.CK1', new Uint8Array(1000).fill(7)]];
  const back = await readZip(writeZip(entries));
  assert.deepEqual(back.map(([n]) => n), ['LEVEL01.CK1', 'LEVEL80.CK1']);
  assert.deepEqual([...back[1][1]], [...entries[1][1]]);
});

test('deflated zip entries are unpacked', async () => {
  const data = new Uint8Array(4096).map((_, i) => i % 7);
  const packed = new Uint8Array(deflateRawSync(data));
  // Write the compressed bytes stored, then mark them deflated.
  const zip = writeZip([['levels/LEVEL02.CK1', packed]]);
  const v = new DataView(zip.buffer);
  v.setUint16(8, 8, true);                 // local header: method
  v.setUint32(22, data.length, true);      // local header: uncompressed size
  const dir = zip.length - 22 - (46 + 'levels/LEVEL02.CK1'.length);
  v.setUint16(dir + 10, 8, true);          // central directory: method
  v.setUint32(dir + 24, data.length, true);
  const [[name, bytes]] = await readZip(zip);
  assert.equal(name, 'levels/LEVEL02.CK1');
  assert.deepEqual([...bytes], [...data]);
});

test('crc32 matches the standard check value', () => {
  assert.equal(crc32(new TextEncoder().encode('123456789')), 0xcbf43926);
});

test('a saved game is summarised from its fields', () => {
  const save = new Uint8Array(92);
  const v = new DataView(save.buffer);
  v.setUint16(0, 1, true);   // a ship part
  v.setUint16(6, 1, true);   // the pogo stick
  v.setUint16(8, 1, true);   // another part
  for (const level of [1, 2, 5]) v.setUint16(18 + (level - 1) * 2, 1, true);
  v.setInt16(50, 3, true);
  v.setUint16(52, 5, true);
  v.setInt32(54, 12345, true);
  assert.deepEqual(describeSave(save), { parts: 2, pogo: true, levels: 3, lives: 3, ammo: 5, score: 12345 });
  assert.equal(describeSave(new Uint8Array(10)), null);
});

test('a level pack keeps only level files', () => {
  const pack = packLevels([['dir/level03.ck1', new Uint8Array(1)], ['README.TXT', new Uint8Array(1)], ['LEVEL80.CK1', new Uint8Array(1)], ['LEVEL17.CK1', new Uint8Array(1)]]);
  assert.deepEqual([...pack.keys()], ['LEVEL03.CK1', 'LEVEL80.CK1']);
  assert.ok(isPackLevel('LEVEL16.CK1') && !isPackLevel('LEVEL00.CK1') && !isPackLevel('SAVED1.CK1'));
});

import test from 'node:test';
import assert from 'node:assert/strict';
import { existsSync, readdirSync, readFileSync } from 'node:fs';
import { decodeLZW, decodeRLE, decodeRLEW, decodePlanar, readLevel, soundSamples } from '../src/formats.js';
import { createCatalog } from '../src/catalog.js';

const wrap = (size, data) => Uint8Array.of(size & 255, size >> 8 & 255, size >> 16 & 255, size >> 24 & 255, ...data);
test('RLE literal and repeat packets, including original preview padding', () => {
  assert.deepEqual([...decodeRLE(wrap(6, [0x81, 10, 20, 1, 30]))], [10, 20, 30, 30, 30, 30]);
  assert.deepEqual([...decodeRLE(wrap(2, [0, 99]))], [99, 99]);
  assert.throws(() => decodeRLE(wrap(5, [0x84, 1])), /Truncated/);
});
test('RLEW distinguishes literals, repeated words, and escaped marker', () => {
  const bytes = wrap(8, [0x34,0x12,0xFE,0xFE,2,0,0x78,0x56,0xFE,0xFE,1,0,0xFE,0xFE]);
  assert.deepEqual([...decodeRLEW(bytes)], [0x34,0x12,0x78,0x56,0x78,0x56,0xFE,0xFE]);
  assert.throws(() => decodeRLEW(wrap(2, [0xFE,0xFE,2,0,0,0])), /exceeds/);
});
function pack9(codes) {
  const bits = codes.map(c => c.toString(2).padStart(9, '0')).join('');
  return [...bits.match(/.{1,8}/g)].map(s => parseInt(s.padEnd(8, '0'), 2));
}
test('LZW next-entry special case and length/termination guards', () => {
  assert.deepEqual([...decodeLZW(wrap(3, [12,0,...pack9([65,258,257])]))], [65,65,65]);
  assert.throws(() => decodeLZW(wrap(3, [12,0,...pack9([65,259,257])])), /dictionary/);
  assert.throws(() => decodeLZW(wrap(2, [12,0,...pack9([65,257])])), /mismatch/);
  assert.throws(() => decodeLZW(wrap(1, [12,0,...pack9([65])])), /end marker/);
});
test('Planar component weights, MSB pixel order, and AND transparency', () => {
  const image = decodePlanar(Uint8Array.of(128,64,32,16,8), { width:8,height:1,masked:true });
  assert.deepEqual([...image.rgba.subarray(0,4)], [0,0,170,255]);
  assert.deepEqual([...image.rgba.subarray(4,8)], [0,170,0,255]);
  assert.equal(image.rgba[4 * 4 + 3], 0);
  assert.throws(() => decodePlanar(new Uint8Array(1), { width:8,height:1 }), /beyond/);
});
test('Sound synthesis retains silence and duration and produces audible samples', () => {
  const samples = soundSamples({ divisors: Uint16Array.of(0, 1000, 0), rate:140 }, 44100);
  assert.equal(samples.length, 945);
  assert.ok(samples.slice(0, 315).every(v => v === 0));
  assert.ok(samples.slice(315, 630).some(v => v > 0));
  assert.ok(samples.slice(315, 630).some(v => v < 0));
  assert.ok(samples.slice(630).every(v => v === 0));
});
test('Invalid companion files report an issue without losing other assets', () => {
  const c = createCatalog(new Map([['EGAHEAD.CK1',new Uint8Array(1)], ['HELPTEXT.CK1', Uint8Array.of(72,105)]]));
  assert.equal(c.errors.length,1);
  assert.equal(c.assets.find(a=>a.kind==='Text').text,'Hi');
});

test('Original Keen 1 archives decode completely', { skip: !existsSync('game/EGALATCH.CK1') }, () => {
  const files = new Map(readdirSync('game').filter(n=>!n.startsWith('.')).map(name => [name.toUpperCase(),new Uint8Array(readFileSync('game/'+name))]));
  const c = createCatalog(files);
  assert.deepEqual(c.errors, []);
  const count = kind => c.assets.filter(a=>a.kind===kind).length;
  assert.equal(count('Tiles'),611); assert.equal(count('Sprites'),119);
  assert.equal(count('Font'),257); assert.equal(count('Pictures'),21); // 256 glyphs plus the composed sheet
  assert.equal(count('Maps'),19); assert.equal(count('Sounds'),63);
  assert.equal(count('Files'),files.size);
  assert.equal(c.graphics.header.latchPlane,29920);
  const map = readLevel(files.get('LEVEL01.CK1'));
  assert.equal(map.width,120); assert.equal(map.height,21);
  assert.ok(c.assets.filter(a=>a.kind==='Maps').every(m=>m.tiles.every(id=>id<611)));
  assert.ok(c.graphics.sprites.every(s=>s.rgba.some((v,i)=>i%4===3&&v===0)));
  for (const sound of c.assets.filter(a=>a.kind==='Sounds')) assert.ok(soundSamples(sound).every(Number.isFinite));
});

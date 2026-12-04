import test from 'node:test';
import assert from 'node:assert/strict';
import { existsSync, readdirSync, readFileSync } from 'node:fs';
import { decodeRLEW, readLevel } from '../src/formats.js';
import { blankLevel, writeLevel, encodeRLEW, resizeLevel, LevelDocument, copyRegion, lineCells, validateDimensions } from '../src/level-model.js';

test('Level export preserves unknown header words, padding, marker IDs and trailing data', () => {
  const level = blankLevel(3,3,0xFEFE);
  level.header[8]=123;
  level.tilePadding=Uint8Array.of(1,2,3,4,5,6,7,8,9,10,11,12,13,14);
  level.objectPadding=level.tilePadding.slice().reverse();
  level.trailing=Uint8Array.of(91,17);
  level.objects[4]=65535;
  const restored=readLevel(writeLevel(level));
  for(const key of ['tiles','objects','tilePadding','objectPadding','trailing']) assert.deepEqual(restored[key],level[key]);
  assert.equal(restored.header[8],123);
  assert.equal(new DataView(restored.header.buffer).getUint16(14,true),32);
});
test('RLEW splits long runs and escapes the marker without data loss', () => {
  const raw=new Uint8Array(140000).fill(0xFE);
  assert.deepEqual(decodeRLEW(encodeRLEW(raw)),raw);
  assert.throws(()=>encodeRLEW(Uint8Array.of(1)),/complete words/);
});
test('A stroke is one undo action, including repeated cell edits and both layers', () => {
  const d=new LevelDocument('LEVEL17.CK1',blankLevel(4,4));
  d.begin('Stroke');d.set('tiles',1,1,22);d.set('tiles',1,1,23);d.set('objects',1,1,255);d.set('tiles',-1,0,10);
  assert.equal(d.commit(),true);assert.equal(d.undoStack.length,1);assert.equal(d.dirty,true);
  d.undo();assert.equal(d.level.tiles[5],143);assert.equal(d.level.objects[5],0);assert.equal(d.dirty,false);
  d.redo();assert.equal(d.level.tiles[5],23);assert.equal(d.level.objects[5],255);
  d.undo();d.set('tiles',0,0,1);d.commit();assert.equal(d.redo(),false);
  d.begin();d.set('tiles',0,0,2);d.cancel();assert.equal(d.level.tiles[0],1);
});
test('Flood fill respects boundaries and leaves the object layer intact', () => {
  const level=blankLevel(5,5,0);for(let y=0;y<5;y++)level.tiles[y*5+2]=1;level.objects[0]=255;
  const d=new LevelDocument('LEVEL17.CK1',level);d.fill('tiles',0,0,2);
  assert.equal(d.level.tiles.filter(n=>n===2).length,10);assert.equal(d.level.tiles.filter(n=>n===0).length,10);assert.equal(d.level.objects[0],255);
  d.undo();assert.deepEqual(d.level.tiles,level.tiles);
});
test('Selection paste copies both layers, clips edges and undoes atomically', () => {
  const source=blankLevel(3,3,9);source.objects[4]=255;
  const region=copyRegion(source,{x:0,y:0,width:2,height:2});
  const d=new LevelDocument('LEVEL17.CK1',blankLevel(3,3));
  d.paste(region,1,1);assert.equal(d.level.objects[8],255);assert.equal(d.level.tiles[8],9);
  d.undo();assert.equal(d.level.objects[8],0);assert.equal(d.level.tiles[8],143);
  d.paste(region,2,2);assert.equal(d.level.tiles.filter(n=>n===9).length,1);
});
test('Resize retains aligned content and undo restores cropped content', () => {
  const original=blankLevel(5,5);original.tiles[0]=22;original.objects[12]=255;
  const centered=resizeLevel(original,7,7,143,'center');assert.equal(centered.tiles[8],22);assert.equal(centered.objects[24],255);
  const d=new LevelDocument('LEVEL17.CK1',original);d.replace(resizeLevel(original,3,3,143,'center'));
  assert.equal(d.level.objects[4],255);d.undo();assert.deepEqual(d.level.tiles,original.tiles);assert.deepEqual(d.level.objects,original.objects);d.redo();assert.equal(d.level.width,3);
});
test('Draft restoration retains unsaved status and saved baseline', () => {
  const d=new LevelDocument('LEVEL17.CK1',blankLevel(3,3));d.set('objects',1,1,255);d.commit();
  const restored=LevelDocument.restore(d.serialize());assert.equal(restored.dirty,true);assert.equal(restored.level.objects[4],255);
  restored.markSaved();assert.equal(restored.dirty,false);
});
test('Stroke interpolation has no holes and dimensions respect the 16-bit plane length', () => {
  const cells=lineCells({x:1,y:8},{x:13,y:0});assert.deepEqual(cells[0],{x:1,y:8});assert.deepEqual(cells.at(-1),{x:13,y:0});
  for(let i=1;i<cells.length;i++)assert.ok(Math.abs(cells[i].x-cells[i-1].x)<=1&&Math.abs(cells[i].y-cells[i-1].y)<=1);
  assert.throws(()=>validateDimensions(256,256),/32,760/);assert.throws(()=>validateDimensions(2,3));validateDimensions(120,21);
});
test('All original levels round-trip with identical expanded file bytes', {skip:!existsSync('game/LEVEL01.CK1')}, () => {
  const names=readdirSync('game').filter(n=>/^LEVEL\d+\.CK1$/i.test(n));assert.equal(names.length,19);
  for(const name of names){const raw=new Uint8Array(readFileSync('game/'+name));assert.deepEqual(decodeRLEW(writeLevel(readLevel(raw))),decodeRLEW(raw),name);}
});

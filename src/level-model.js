import { readLevel } from './formats.js';

export function validateDimensions(width, height) {
  if (!Number.isInteger(width) || !Number.isInteger(height) || width < 3 || height < 3 || width > 256 || height > 256 || Math.ceil(width * height * 2 / 16) * 16 > 65535) {
    throw new Error('Use 3–256 tiles per side, with at most 32,760 tiles in total.');
  }
}
export function cloneLevel(level) {
  const copy = { ...level };
  for (const key of ['tiles','objects','header','tilePadding','objectPadding','trailing']) if (level[key]) copy[key] = level[key].slice();
  return copy;
}
export function blankLevel(width = 64, height = 32, fill = 143) {
  validateDimensions(width, height);
  return { width, height, tiles: new Uint16Array(width * height).fill(fill), objects: new Uint16Array(width * height), header: new Uint8Array(32) };
}
// Keen's word RLE: marker, repeat count, value. Escape literal marker words.
export function encodeRLEW(expanded) {
  if (expanded.length % 2) throw new Error('RLEW needs complete words.');
  const source = new DataView(expanded.buffer, expanded.byteOffset, expanded.byteLength), words = [];
  for (let offset = 0; offset < expanded.length;) {
    const value = source.getUint16(offset, true); let count = 1;
    while (offset + count * 2 < expanded.length && count < 65535 && source.getUint16(offset + count * 2, true) === value) count++;
    if (count >= 3 || value === 0xFEFE) words.push(0xFEFE, count, value);
    else for (let i = 0; i < count; i++) words.push(value);
    offset += count * 2;
  }
  const bytes = new Uint8Array(4 + words.length * 2), data = new DataView(bytes.buffer);
  data.setUint32(0, expanded.length, true);
  words.forEach((word, i) => data.setUint16(4 + i * 2, word, true));
  return bytes;
}
export function writeLevel(level) {
  validateDimensions(level.width, level.height);
  const cells = level.width * level.height, plane = Math.ceil(cells * 2 / 16) * 16;
  for (const key of ['tiles', 'objects']) {
    if (level[key].length !== cells || [...level[key]].some(n => !Number.isInteger(n) || n < 0 || n > 65535)) throw new Error(`Invalid ${key} plane.`);
  }
  const trailing = level.trailing || new Uint8Array(0);
  const expanded = new Uint8Array(32 + plane * 2 + trailing.length), data = new DataView(expanded.buffer);
  if (level.header) expanded.set(level.header.subarray(0,32));
  data.setUint16(0,level.width,true); data.setUint16(2,level.height,true); data.setUint16(4,2,true); data.setUint16(14,plane,true);
  for (let i = 0; i < cells; i++) { data.setUint16(32+i*2,level.tiles[i],true); data.setUint16(32+plane+i*2,level.objects[i],true); }
  const paddingLength = plane - cells * 2;
  if (level.tilePadding?.length === paddingLength) expanded.set(level.tilePadding,32+cells*2);
  if (level.objectPadding?.length === paddingLength) expanded.set(level.objectPadding,32+plane+cells*2);
  expanded.set(trailing,32+plane*2);
  return encodeRLEW(expanded);
}
export function resizeLevel(level, width, height, fill = 143, anchor = 'top-left') {
  validateDimensions(width,height);
  const result = blankLevel(width,height,fill);
  result.header = level.header?.slice() || new Uint8Array(32);
  const dx = anchor === 'center' ? Math.floor((width-level.width)/2) : 0;
  const dy = anchor === 'center' ? Math.floor((height-level.height)/2) : 0;
  for (let y=0;y<level.height;y++) for(let x=0;x<level.width;x++) {
    const nx=x+dx,ny=y+dy;
    if(nx>=0&&ny>=0&&nx<width&&ny<height) for(const key of ['tiles','objects']) result[key][ny*width+nx]=level[key][y*level.width+x];
  }
  return result;
}
export function lineCells(a,b) {
  const cells=[]; let x=a.x,y=a.y,dx=Math.abs(b.x-x),sx=x<b.x?1:-1,dy=-Math.abs(b.y-y),sy=y<b.y?1:-1,error=dx+dy;
  for (;;) { cells.push({x,y}); if(x===b.x&&y===b.y) break; const doubled=2*error; if(doubled>=dy){error+=dy;x+=sx;} if(doubled<=dx){error+=dx;y+=sy;} }
  return cells;
}
export function rectangle(a,b) { return { x:Math.min(a.x,b.x),y:Math.min(a.y,b.y),width:Math.abs(a.x-b.x)+1,height:Math.abs(a.y-b.y)+1 }; }
export function copyRegion(level, region, layers = ['tiles','objects']) {
  const copy={width:region.width,height:region.height};
  for(const layer of layers) {
    copy[layer]=new Uint16Array(region.width*region.height);
    for(let y=0;y<region.height;y++) for(let x=0;x<region.width;x++) copy[layer][y*region.width+x]=level[layer][(region.y+y)*level.width+region.x+x];
  }
  return copy;
}
export class LevelDocument {
  constructor(name, level) { this.name=name; this.level=cloneLevel(level); this.saved=writeLevel(level); this.undoStack=[]; this.redoStack=[]; this.pending=null; this.revision=0; }
  get dirty() { const bytes=writeLevel(this.level); return bytes.length!==this.saved.length||bytes.some((n,i)=>n!==this.saved[i]); }
  begin(label='Paint') { if (this.pending) this.commit(); this.pending={label,changes:new Map()}; }
  set(layer,x,y,value) {
    if(x<0||y<0||x>=this.level.width||y>=this.level.height) return;
    if(!this.pending) this.begin();
    const i=y*this.level.width+x, plane=this.level[layer], key=`${layer}:${i}`;
    if(plane[i]===value) return;
    const existing=this.pending.changes.get(key);
    this.pending.changes.set(key,{layer,i,before:existing?.before??plane[i],after:value});plane[i]=value;
  }
  commit() {
    if(!this.pending) return false;
    const changes=[...this.pending.changes.values()].filter(c=>c.before!==c.after),label=this.pending.label;this.pending=null;
    if(!changes.length) return false;
    this.record({label,changes});return true;
  }
  record(action) { this.undoStack.push(action);if(this.undoStack.length>100)this.undoStack.shift();this.redoStack=[];this.revision++; }
  cancel() { if(this.pending){for(const c of this.pending.changes.values())this.level[c.layer][c.i]=c.before;this.pending=null;} }
  replace(level,label='Resize level') { this.commit();const before=cloneLevel(this.level);this.level=cloneLevel(level);this.record({label,before,after:cloneLevel(level)}); }
  undo() { this.commit();const a=this.undoStack.pop();if(!a)return false;if(a.changes)for(const c of a.changes)this.level[c.layer][c.i]=c.before;else this.level=cloneLevel(a.before);this.redoStack.push(a);this.revision++;return true; }
  redo() { this.commit();const a=this.redoStack.pop();if(!a)return false;if(a.changes)for(const c of a.changes)this.level[c.layer][c.i]=c.after;else this.level=cloneLevel(a.after);this.undoStack.push(a);this.revision++;return true; }
  fill(layer,x,y,value) {
    const {width,height}=this.level,plane=this.level[layer],old=plane[y*width+x];if(old===value)return false;
    this.begin('Flood fill');const queue=[y*width+x],seen=new Uint8Array(width*height);seen[queue[0]]=1;
    for(let i=0;i<queue.length;i++){const n=queue[i],cx=n%width,cy=Math.floor(n/width);this.set(layer,cx,cy,value);for(const next of [cx>0?n-1:-1,cx<width-1?n+1:-1,cy>0?n-width:-1,cy<height-1?n+width:-1])if(next>=0&&!seen[next]&&plane[next]===old){seen[next]=1;queue.push(next);}}
    return this.commit();
  }
  paste(copy,x,y,layers=Object.keys(copy).filter(k=>k==='tiles'||k==='objects'),label='Paste selection') {
    this.begin(label);for(const layer of layers)if(copy[layer])for(let yy=0;yy<copy.height;yy++)for(let xx=0;xx<copy.width;xx++)this.set(layer,x+xx,y+yy,copy[layer][yy*copy.width+xx]);return this.commit();
  }
  markSaved() { this.saved=writeLevel(this.level); }
  serialize() { return {name:this.name,bytes:writeLevel(this.level),saved:this.saved}; }
  static restore(state) { const d=new LevelDocument(state.name,readLevel(state.bytes));d.saved=state.saved;return d; }
}

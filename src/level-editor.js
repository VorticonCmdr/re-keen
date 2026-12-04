import './level-editor.css';
import { readGraphics, readLevel } from './formats.js';
import { readExecutable, describeTile } from './executable.js';
import { hydrate } from './icons.js';
import { LevelDocument, blankLevel, resizeLevel, writeLevel, lineCells, rectangle, copyRegion } from './level-model.js';
import { checkLevel, objectNames } from './level-checks.js';
import { setPlaytest, writeZip, readFileList, readDrop, isPackLevel, download as offerDownload } from './game-store.js';

const $ = id => document.getElementById(id);
const make = (tag, className, text) => { const n=document.createElement(tag);if(className)n.className=className;if(text!==undefined)n.textContent=text;return n; };
const names = objectNames;
const spriteNames = { 1:'YORPSTAND1',2:'GARGSTAND1',3:'VORTSTAND1',4:'CANSTAND1',5:'TANKLEFT1',255:'KEENWALKR1' };
const zoomSteps=[.25,.5,.75,1,1.5,2,3,4,6,8];
function showZoom(){const preset=zoomSteps.includes(zoom),custom=$('zoom-custom');custom.hidden=preset;custom.textContent=`${Math.round(zoom*100)}%`;$('zoom').value=preset?zoom:'custom';}
let files=new Map(), documents=new Map(), current=null, graphics=null, tileImages=[], spriteImages=new Map();
let layer='tiles',tool='brush',selectedTile=143,selectedObject=1,eraseTile=143,zoom=2,camera={x:0,y:0};
let cursor={x:0,y:0},hover=null,selection=null,clipboard=null,pasting=false,drag=null,spaceHeld=false;
let favorites=new Set(),recent=[],favoritesOnly=false,settingsMode='new',saveTimer,drawPending=false,miniDirty=true,loaded=false,importGeneration=0;
let database,storageOK=true,dirtyCache=false,tileInfo=null;
const GRAPHICS_FILES=['EGAHEAD.CK1','EGALATCH.CK1','EGASPRIT.CK1'];
const isSupport=name=>GRAPHICS_FILES.includes(name)||name.endsWith('.EXE');
const canvas=$('map'),ctx=canvas.getContext('2d'),viewport=$('viewport');
const picked = () => layer==='tiles'?selectedTile:selectedObject;
const isWorld = () => current?.name === 'LEVEL80.CK1';
const isPlayable = name => /^LEVEL(0[1-9]|1[0-6]|80)\.CK1$/.test(name||'');
function objectName(id) { return isWorld() && id>0 && id<=16 ? `Level ${id} entrance` : isWorld()&&id!==0&&id!==255 ? `Map marker ${id}` : names[id]||`Object ${id}`; }
function message(text,error=false) { $('message').textContent=text;$('message').classList.toggle('error',error); }
function imageCanvas(asset) {const c=make('canvas');c.width=asset.width;c.height=asset.height;c.getContext('2d').putImageData(new ImageData(asset.rgba,asset.width,asset.height),0,0);return c;}
function setGraphics(g) {
  graphics=g;tileImages=g.tiles.map(imageCanvas);spriteImages=new Map(g.sprites.map(s=>[s.name,imageCanvas(s)]));
  $('erase-tile').max=g.tiles.length-1;$('background-tile').max=g.tiles.length-1;
  // Collision and behaviour flags live inside the executable; read them when it is supplied.
  tileInfo=null;
  for(const [name,bytes] of files)if(name.endsWith('.EXE'))try{tileInfo=readExecutable(bytes,g.tiles.length).tileInfo?.tiles||null;if(tileInfo)break;}catch{}
  $('show-solid').disabled=!tileInfo;$('palette-kind').disabled=!tileInfo;if(!tileInfo){$('show-solid').checked=false;$('palette-kind').value='all';}
}
function tileKind(id) {
  const t=tileInfo?.[id];if(!t)return'';
  return t.behaviour<0?'foreground':t.behaviour===1?'hazard':t.behaviour>=6&&t.behaviour<=16||t.behaviour>=18&&t.behaviour<=21?'item':t.behaviour>1?'special':t.top||t.right||t.bottom||t.left?'solid':'background';
}
function tileSummary(id) {
  const d=describeTile(tileInfo?.[id]);if(!d)return'';
  return d.behaviour!=='None'?d.behaviour:d.solid==='None'?'Background':d.solid==='All sides'?(d.surface==='Solid'?'Solid':`Solid, ${d.surface.toLowerCase()} top`):`Solid: ${d.solid}`;
}
function drawCollision(m,cx,cy,x,y,s) {
  const at=(dx,dy)=>{const nx=cx+dx,ny=cy+dy;return nx<0||ny<0||nx>=m.width||ny>=m.height?null:tileInfo[m.tiles[ny*m.width+nx]];},t=at(0,0);if(!t)return;
  if(t.behaviour===1){ctx.fillStyle='#ff3b3b59';ctx.fillRect(x,y,s,s);}else if(t.behaviour>1){ctx.fillStyle='#50e0ff4d';ctx.fillRect(x,y,s,s);}
  // Only outer faces are outlined: an edge shared with another solid face is interior.
  const e=Math.max(2,Math.round(s/8));ctx.fillStyle=t.top>1?'#63d7ff':'#ff4fd8';
  if(t.top&&!at(0,-1)?.bottom)ctx.fillRect(x,y,s,e);ctx.fillStyle='#ff4fd8';
  if(t.bottom&&!at(0,1)?.top)ctx.fillRect(x,y+s-e,s,e);if(t.left&&!at(-1,0)?.right)ctx.fillRect(x,y,e,s);if(t.right&&!at(1,0)?.left)ctx.fillRect(x+s-e,y,e,s);
}
function scheduleDraw() {if(drawPending)return;drawPending=true;requestAnimationFrame(()=>{drawPending=false;draw();});}
function cellSize(){return 16*zoom;}
function clampCamera() {
  if(!current)return;const w=viewport.clientWidth/cellSize(),h=viewport.clientHeight/cellSize(),m=current.level;
  camera.x=m.width<w?(m.width-w)/2:Math.max(-1,Math.min(m.width-w+1,camera.x));
  camera.y=m.height<h?(m.height-h)/2:Math.max(-1,Math.min(m.height-h+1,camera.y));
}
function resizeCanvas() {const dpr=devicePixelRatio||1;canvas.width=Math.round(viewport.clientWidth*dpr);canvas.height=Math.round(viewport.clientHeight*dpr);clampCamera();scheduleDraw();}
new ResizeObserver(resizeCanvas).observe(viewport);
function drawTile(id,x,y,s,opacity=1) {
  ctx.globalAlpha=opacity;
  if(tileImages[id])ctx.drawImage(tileImages[id],x,y,s,s);
  else {ctx.fillStyle=id===143?'#aaa':`hsl(${(id*37)%360} 25% 35%)`;ctx.fillRect(x,y,s,s);if(s>=20){ctx.fillStyle='#fff';ctx.font=`${Math.max(8,s*.25)}px monospace`;ctx.fillText(id,x+2,y+s*.65);}}
  ctx.globalAlpha=1;
}
function drawObject(id,x,y,s,opacity=1) {
  if(!id)return;ctx.globalAlpha=opacity;
  const sprite=!isWorld()&&spriteImages.get(spriteNames[id]);
  if(sprite)ctx.drawImage(sprite,x,y+s-sprite.height/16*s,sprite.width/16*s,sprite.height/16*s);
  else {ctx.fillStyle=id===255?'#9edbbf':'#f0bb66';ctx.globalAlpha=opacity*.75;ctx.fillRect(x+1,y+1,s-2,s-2);ctx.globalAlpha=opacity;}
  if(s>=12){ctx.font=`600 ${Math.min(12,Math.max(7,s*.28))}px monospace`;const text=String(id),w=ctx.measureText(text).width+5;ctx.fillStyle='#15212cdd';ctx.fillRect(x,y+s-13,w,13);ctx.fillStyle=id===255?'#baf4d4':'#ffe0a1';ctx.fillText(text,x+2,y+s-3);}
  ctx.globalAlpha=1;
}
function draw() {
  const dpr=devicePixelRatio||1,w=viewport.clientWidth,h=viewport.clientHeight,s=cellSize();
  ctx.setTransform(dpr,0,0,dpr,0,0);ctx.imageSmoothingEnabled=false;ctx.clearRect(0,0,w,h);ctx.fillStyle='#0e1520';ctx.fillRect(0,0,w,h);
  if(!current)return;
  const m=current.level,x0=Math.max(0,Math.floor(camera.x)-1),y0=Math.max(0,Math.floor(camera.y)-2),x1=Math.min(m.width,Math.ceil(camera.x+w/s)+1),y1=Math.min(m.height,Math.ceil(camera.y+h/s)+1);
  for(let y=y0;y<y1;y++)for(let x=x0;x<x1;x++)drawTile(m.tiles[y*m.width+x],(x-camera.x)*s,(y-camera.y)*s,s);
  if(tileInfo&&$('show-solid').checked)for(let y=y0;y<y1;y++)for(let x=x0;x<x1;x++)drawCollision(m,x,y,(x-camera.x)*s,(y-camera.y)*s,s);
  if($('show-objects').checked)for(let y=y0;y<y1;y++)for(let x=x0;x<x1;x++)drawObject(m.objects[y*m.width+x],(x-camera.x)*s,(y-camera.y)*s,s);
  if($('show-grid').checked&&s>=10){ctx.strokeStyle='#16233235';ctx.lineWidth=1;ctx.beginPath();for(let x=x0;x<=x1;x++){const px=Math.round((x-camera.x)*s)+.5;ctx.moveTo(px,Math.max(0,-camera.y*s));ctx.lineTo(px,Math.min(h,(m.height-camera.y)*s));}for(let y=y0;y<=y1;y++){const py=Math.round((y-camera.y)*s)+.5;ctx.moveTo(Math.max(0,-camera.x*s),py);ctx.lineTo(Math.min(w,(m.width-camera.x)*s),py);}ctx.stroke();}
  const region=drag&&['rectangle','select'].includes(drag.type)?rectangle(drag.start,drag.end):selection;
  if(region){ctx.fillStyle='#f1c07822';ctx.strokeStyle='#f1c078';ctx.lineWidth=2;ctx.setLineDash([5,4]);const x=(region.x-camera.x)*s,y=(region.y-camera.y)*s;ctx.fillRect(x,y,region.width*s,region.height*s);ctx.strokeRect(x+1,y+1,region.width*s-2,region.height*s-2);ctx.setLineDash([]);}
  if(pasting&&clipboard&&hover){for(let y=0;y<clipboard.height;y++)for(let x=0;x<clipboard.width;x++){const nx=hover.x+x,ny=hover.y+y;if(nx>=m.width||ny>=m.height)continue;const i=y*clipboard.width+x,px=(nx-camera.x)*s,py=(ny-camera.y)*s;if(clipboard.tiles)drawTile(clipboard.tiles[i],px,py,s,.7);if(clipboard.objects)drawObject(clipboard.objects[i],px,py,s,.8);}ctx.strokeStyle='#b5e2c9';ctx.strokeRect((hover.x-camera.x)*s,(hover.y-camera.y)*s,clipboard.width*s,clipboard.height*s);}
  else if(hover&&['brush','erase'].includes(tool)&&!spaceHeld){const amount=layer==='objects'?1:Number($('brush-size').value),value=tool==='erase'?(layer==='objects'?0:eraseTile):picked();const start=brushOrigin(hover,amount);for(let y=0;y<amount;y++)for(let x=0;x<amount;x++){const xx=start.x+x,yy=start.y+y;if(xx<0||yy<0||xx>=m.width||yy>=m.height)continue;if(layer==='tiles')drawTile(value,(xx-camera.x)*s,(yy-camera.y)*s,s,.5);else drawObject(value,(xx-camera.x)*s,(yy-camera.y)*s,s,.65);}ctx.strokeStyle='#ffe0a1';ctx.lineWidth=1.5;ctx.strokeRect((start.x-camera.x)*s+.5,(start.y-camera.y)*s+.5,amount*s-1,amount*s-1);}
  else if(hover&&!drag&&!spaceHeld&&tool!=='pan'){ctx.strokeStyle='#ffe0a1';ctx.lineWidth=1.5;ctx.strokeRect((hover.x-camera.x)*s+.5,(hover.y-camera.y)*s+.5,s-1,s-1);}
  else if(document.activeElement===viewport){ctx.strokeStyle='#ffe0a1';ctx.lineWidth=2;ctx.strokeRect((cursor.x-camera.x)*s+1,(cursor.y-camera.y)*s+1,s-2,s-2);}
  drawMinimap();
}
function drawMinimap() {
  const mini=$('minimap'),mc=mini.getContext('2d');mc.imageSmoothingEnabled=false;mc.fillStyle='#101925';mc.fillRect(0,0,mini.width,mini.height);
  if(!current)return;const m=current.level,ratio=Math.min((mini.width-8)/m.width,(mini.height-8)/m.height),ox=(mini.width-m.width*ratio)/2,oy=(mini.height-m.height*ratio)/2;
  // A cached thumbnail avoids repainting every level cell on each pointer move.
  if(miniDirty||!current.mini){const thumb=make('canvas');thumb.width=m.width*2;thumb.height=m.height*2;const tc=thumb.getContext('2d');tc.imageSmoothingEnabled=false;for(let i=0;i<m.tiles.length;i++){const x=i%m.width*2,y=Math.floor(i/m.width)*2;if(tileImages[m.tiles[i]])tc.drawImage(tileImages[m.tiles[i]],x,y,2,2);else{tc.fillStyle='#aaa';tc.fillRect(x,y,2,2);}if(m.objects[i]===255){tc.fillStyle='#fff';tc.fillRect(x,y,3,3);}}current.mini=thumb;miniDirty=false;}
  mc.drawImage(current.mini,ox,oy,m.width*ratio,m.height*ratio);mc.strokeStyle='#ffdc9b';mc.lineWidth=1.5;mc.strokeRect(ox+Math.max(0,camera.x)*ratio,oy+Math.max(0,camera.y)*ratio,Math.min(m.width,viewport.clientWidth/cellSize())*ratio,Math.min(m.height,viewport.clientHeight/cellSize())*ratio);
}
function point(event,clamp=false) {
  if(!current)return null;const r=canvas.getBoundingClientRect();let x=Math.floor((event.clientX-r.left)/cellSize()+camera.x),y=Math.floor((event.clientY-r.top)/cellSize()+camera.y);
  if(clamp){x=Math.max(0,Math.min(current.level.width-1,x));y=Math.max(0,Math.min(current.level.height-1,y));}
  return x<0||y<0||x>=current.level.width||y>=current.level.height?null:{x,y};
}
function inspect(p) {
  if(!current||!p)return;cursor={...p};const i=p.y*current.level.width+p.x,m=current.level;
  $('inspect-position').textContent=`${p.x}, ${p.y}`;$('inspect-tile').textContent=`${m.tiles[i]}${tileSummary(m.tiles[i])?` · ${tileSummary(m.tiles[i])}`:''}`;$('inspect-object').textContent=`${m.objects[i]} · ${objectName(m.objects[i])}`;
  $('cell-tile').value=m.tiles[i];$('cell-object').value=m.objects[i];$('cell-edit').hidden=false;
  $('cursor-status').textContent=`${p.x}, ${p.y} · Tile ${m.tiles[i]}${m.objects[i]?` · ${objectName(m.objects[i])}`:''}`;
}
function setZoom(value,anchor=null) {
  const old=cellSize(),a=anchor||{x:viewport.clientWidth/2,y:viewport.clientHeight/2};const world={x:camera.x+a.x/old,y:camera.y+a.y/old};zoom=Math.max(.25,Math.min(8,value));camera.x=world.x-a.x/cellSize();camera.y=world.y-a.y/cellSize();showZoom();clampCamera();scheduleDraw();
}
function fit() {if(!current)return;const target=Math.min((viewport.clientWidth-48)/(current.level.width*16),(viewport.clientHeight-48)/(current.level.height*16));zoom=Math.max(.25,Math.min(4,target));if(zoom>1)zoom=Math.floor(zoom*2)/2;camera={x:0,y:0};showZoom();clampCamera();scheduleDraw();}
function stepZoom(direction,anchor=null) {const next=direction>0?zoomSteps.find(step=>step>zoom+.001):zoomSteps.findLast(step=>step<zoom-.001);if(next)setZoom(next,anchor);}
function setTool(value) {finishDrag();tool=value;pasting=false;$('paste-hint').hidden=true;document.querySelectorAll('[data-tool]').forEach(n=>{const active=n.dataset.tool===tool;n.classList.toggle('active',active);n.setAttribute('aria-pressed',active);});viewport.dataset.tool=value;scheduleDraw();}
function setLayer(value) {finishDrag();layer=value;for(const [id,v] of [['tiles-tab','tiles'],['objects-tab','objects']])$(id).setAttribute('aria-selected',layer===v);for(const [id,v]of[['tile-layer','tiles'],['object-layer','objects']]){$(id).classList.toggle('active',layer===v);$(id).querySelector('.layer-check').textContent=layer===v?'●':'○';}
  if(layer==='objects')$('show-objects').checked=true;
  $('palette-search').value='';$('palette-search').placeholder=layer==='tiles'?'Find a tile by number…':'Find an object…';$('palette').setAttribute('aria-label',layer==='tiles'?'Tile palette':'Object palette');$('palette-hint').textContent=layer==='tiles'?'Right-click to favourite':'Any number is kept';$('palette-kind').hidden=layer!=='tiles';
  $('erase-tile').disabled=layer==='objects';$('brush-size').disabled=layer==='objects';renderPalette();renderSelected();scheduleDraw();
}
function selectValue(id,remember=true) {if(layer==='tiles')selectedTile=id;else selectedObject=id;if(remember){recent=[`${layer}:${id}`,...recent.filter(k=>k!==`${layer}:${id}`)].slice(0,12);scheduleSave();}renderSelected();renderRecent();for(const b of $('palette').querySelectorAll('button[data-id]'))b.classList.toggle('selected',Number(b.dataset.id)===id);scheduleDraw();}
function pick(p) {if(!current||!p)return;selectValue(current.level[layer][p.y*current.level.width+p.x]);message(`Picked ${layer==='tiles'?'tile':objectName(picked())} ${picked()}.`);}
function drawPaletteImage(target,id,isObject=false){const tc=target.getContext('2d');tc.imageSmoothingEnabled=false;tc.clearRect(0,0,target.width,target.height);const image=isObject&&!isWorld()?spriteImages.get(spriteNames[id]):!isObject?tileImages[id]:null;if(image){const z=Math.min(target.width/image.width,target.height/image.height);tc.drawImage(image,(target.width-image.width*z)/2,(target.height-image.height*z)/2,image.width*z,image.height*z);}else {tc.fillStyle=isObject?'#f0c481':'#9eacbb';tc.font=`${isObject?12:10}px monospace`;tc.textAlign='center';tc.fillText(id,target.width/2,target.height/2+4);}}
function paletteButton(id,compact=false) {
  const b=make('button',`palette-tile${id===picked()?' selected':''}${favorites.has(`${layer}:${id}`)?' favorite':''}`);b.dataset.id=id;b.title=layer==='tiles'?`Tile ${id}${tileSummary(id)?` · ${tileSummary(id)}`:''}`:`${objectName(id)} · ID ${id}`;b.setAttribute('aria-label',layer==='tiles'?`Tile ${id}`:`${objectName(id)}, object ${id}`);
  const c=make('canvas');c.width=32;c.height=32;drawPaletteImage(c,id,layer==='objects');b.append(c,make('span','',layer==='tiles'?String(id):objectName(id)));if(layer==='objects'&&!compact)b.append(make('small','',String(id)));
  b.addEventListener('click',()=>selectValue(id));b.addEventListener('contextmenu',e=>{e.preventDefault();toggleFavorite(`${layer}:${id}`);});return b;
}
function renderPalette() {
  const kind=$('palette-kind').value,query=$('palette-search').value.trim().toLowerCase(),used=new Set(current?.level[layer]||[]),original=layer==='tiles'?Array.from({length:graphics?.tiles.length||0},(_,i)=>i):[...new Set([0,...(isWorld()?Array.from({length:16},(_,i)=>i+1):[1,2,3,4,5,6,7,8,9,10]),255,...used])].sort((a,b)=>a-b);
  const ids=original.filter(id=>(!favoritesOnly||favorites.has(`${layer}:${id}`))&&(!$('used-only').checked||used.has(id))&&(layer!=='tiles'||kind==='all'||(kind==='animated'?tileInfo?.[id]?.frames>1:tileKind(id)===kind))&&(!query||`${id} ${layer==='objects'?objectName(id):''}`.toLowerCase().includes(query)));
  $('palette-count').textContent=`${ids.length} ${layer==='tiles'?'tiles':'objects'}`;$('palette').classList.toggle('object-palette',layer==='objects');$('palette').replaceChildren(...ids.map(id=>paletteButton(id)));
  if(!ids.length)$('palette').append(make('p','palette-empty',graphics||layer==='objects'?'No matches. Try clearing the filters.':'Open EGAHEAD, EGALATCH, and EGASPRIT to load the tile palette.'));
  if(layer==='objects') {const field=make('div','custom-object'),label=make('label','','Custom object ID'),input=make('input');input.type='number';input.min=0;input.max=65535;input.value=selectedObject;input.setAttribute('aria-label','Custom object ID');const b=make('button','','Use');b.addEventListener('click',()=>{const n=Number(input.value);if(Number.isInteger(n)&&n>=0&&n<=65535)selectValue(n);else message('Use an object number between 0 and 65535.',true);});label.append(input);field.append(label,b);$('palette').append(field);}
  renderRecent();
}
function renderRecent() {const ids=recent.filter(key=>key.startsWith(`${layer}:`)).slice(0,6).map(key=>Number(key.split(':')[1]));$('recent').replaceChildren(...ids.map(id=>paletteButton(id,true)));$('recent').hidden=!ids.length;}
function renderSelected() {drawPaletteImage($('selected-preview'),picked(),layer==='objects');$('selected-name').textContent=layer==='tiles'?`Tile ${selectedTile}`:objectName(selectedObject);$('selected-subtitle').textContent=layer==='tiles'?(tileSummary(selectedTile)||'Scenery layer'):`ID ${selectedObject} · Object layer`;$('favorite-selected').textContent=favorites.has(`${layer}:${picked()}`)?'★':'☆';}
function toggleFavorite(key) {if(favorites.has(key))favorites.delete(key);else favorites.add(key);renderPalette();renderSelected();scheduleSave();}
function brushOrigin(p,amount) {return {x:p.x-Math.floor((amount-1)/2),y:p.y-Math.floor((amount-1)/2)};}
function paint(p,erasing=false) {const amount=layer==='objects'?1:Number($('brush-size').value),start=brushOrigin(p,amount),value=erasing?(layer==='objects'?0:eraseTile):picked();for(let y=0;y<amount;y++)for(let x=0;x<amount;x++)current.set(layer,start.x+x,start.y+y,value);miniDirty=true;scheduleDraw();}
function pointerDown(event) {
  if(!current||event.button===2)return;
  viewport.focus({preventScroll:true});const p=point(event);if(p)inspect(p);
  if(event.button===1||spaceHeld||tool==='pan'){event.preventDefault();drag={type:'pan',sx:event.clientX,sy:event.clientY,camera:{...camera},id:event.pointerId};canvas.setPointerCapture(event.pointerId);viewport.classList.add('panning');return;}
  if(!p)return;event.preventDefault();hover=p;
  if(event.altKey||tool==='pick'){pick(p);return;}
  if(pasting&&clipboard){current.paste(clipboard,p.x,p.y);pasting=false;$('paste-hint').hidden=true;selection={...p,width:Math.min(clipboard.width,current.level.width-p.x),height:Math.min(clipboard.height,current.level.height-p.y)};afterEdit('Pasted selection.');return;}
  if(tool==='fill'){if(current.fill(layer,p.x,p.y,picked()))afterEdit('Filled connected area.');return;}
  drag={type:tool,start:p,end:p,last:p,id:event.pointerId};canvas.setPointerCapture(event.pointerId);
  if(tool==='brush'||tool==='erase'){current.begin(tool==='erase'?'Erase stroke':'Brush stroke');paint(p,tool==='erase');}
  scheduleDraw();
}
function pointerMove(event) {
  const p=point(event,!!drag&&drag.type!=='pan');hover=p;if(p)inspect(p);
  if(drag){if(drag.type==='pan'){camera.x=drag.camera.x-(event.clientX-drag.sx)/cellSize();camera.y=drag.camera.y-(event.clientY-drag.sy)/cellSize();clampCamera();}
    else if(p){drag.end=p;if(drag.type==='brush'||drag.type==='erase'){for(const cell of lineCells(drag.last,p))paint(cell,drag.type==='erase');drag.last=p;}}
  }
  scheduleDraw();
}
function finishDrag(cancel=false) {
  if(!drag)return;const active=drag;drag=null;viewport.classList.remove('panning');
  if(canvas.hasPointerCapture(active.id))canvas.releasePointerCapture(active.id);
  if(cancel){current?.cancel();miniDirty=true;scheduleDraw();return;}
  if(active.type==='brush'||active.type==='erase'){if(current.commit())afterEdit();}
  else if(active.type==='select'){selection=rectangle(active.start,active.end);updateSelection();message(`Selected ${selection.width} × ${selection.height} tiles. Copy includes both layers.`);}
  else if(active.type==='rectangle'){const r=rectangle(active.start,active.end);current.begin('Draw rectangle');for(let y=0;y<r.height;y++)for(let x=0;x<r.width;x++)if(!$('outline').checked||x===0||y===0||x===r.width-1||y===r.height-1)current.set(layer,r.x+x,r.y+y,picked());if(current.commit())afterEdit('Rectangle painted.');}
  scheduleDraw();
}
function updateSelection(){ $('selection-actions').hidden=!selection;$('selection-size').textContent=selection?`${selection.width} × ${selection.height}`:'';$('paste').disabled=!clipboard; }
canvas.addEventListener('pointerdown',pointerDown);canvas.addEventListener('pointermove',pointerMove);canvas.addEventListener('pointerup',()=>finishDrag());canvas.addEventListener('pointercancel',()=>finishDrag(true));canvas.addEventListener('lostpointercapture',()=>{if(drag)finishDrag();});canvas.addEventListener('pointerleave',()=>{if(!drag){hover=null;scheduleDraw();}});
canvas.addEventListener('contextmenu',e=>{e.preventDefault();pick(point(e));});
viewport.addEventListener('wheel',event=>{if(!current)return;event.preventDefault();if(event.ctrlKey||event.metaKey){const r=viewport.getBoundingClientRect();setZoom(zoom*Math.exp(-Math.max(-60,Math.min(60,event.deltaY))*.012),{x:event.clientX-r.left,y:event.clientY-r.top});}else{camera.x+=(event.shiftKey&&!event.deltaX?event.deltaY:event.deltaX)/cellSize();camera.y+=(event.shiftKey?0:event.deltaY)/cellSize();clampCamera();scheduleDraw();}}, {passive:false});
function minimapJump(event){if(!current)return;const mini=$('minimap'),r=mini.getBoundingClientRect(),m=current.level,ratio=Math.min((mini.width-8)/m.width,(mini.height-8)/m.height),ox=(mini.width-m.width*ratio)/2,oy=(mini.height-m.height*ratio)/2;camera.x=((event.clientX-r.left)/r.width*mini.width-ox)/ratio-viewport.clientWidth/cellSize()/2;camera.y=((event.clientY-r.top)/r.height*mini.height-oy)/ratio-viewport.clientHeight/cellSize()/2;clampCamera();scheduleDraw();}
$('minimap').addEventListener('pointerdown',event=>{$('minimap').setPointerCapture(event.pointerId);minimapJump(event);});$('minimap').addEventListener('pointermove',event=>{if(event.buttons&1)minimapJump(event);});
function afterEdit(text=null) {cursor={x:Math.min(cursor.x,current.level.width-1),y:Math.min(cursor.y,current.level.height-1)};if(selection&&(selection.x+selection.width>current.level.width||selection.y+selection.height>current.level.height))selection=null;clampCamera();dirtyCache=current.dirty;miniDirty=true;updateDocumentUI();updateSelection();inspect(cursor);validate();scheduleSave();scheduleDraw();if($('used-only').checked)renderPalette();if(text)message(text);}
function updateDocumentUI() {
  const doc=current;$('welcome').hidden=!!doc;$('level-title').textContent=doc?doc.name:'No level';$('dimensions').textContent=doc?`${doc.level.width} × ${doc.level.height} tiles`:'— × — tiles';
  $('undo').disabled=!doc?.undoStack.length;$('redo').disabled=!doc?.redoStack.length;$('resize').disabled=!doc;$('export').disabled=!doc;$('playtest').disabled=!isPlayable(doc?.name);$('playtest').title=doc&&!isPlayable(doc.name)?'Only LEVEL01–16 and the LEVEL80 world map can be play-tested':'Play-test this level in the game (Ctrl/⌘ Enter)';$('export-pack').disabled=![...documents.keys()].some(isPackLevel);
  if(doc){$('draft-state').textContent=dirtyCache?'Unsaved changes':'No changes';$('draft-state').classList.toggle('dirty',dirtyCache);$('map-kind').textContent=isWorld()?'WORLD MAP':'KEEN 1';document.title=`${dirtyCache?'● ':''}${doc.name} · Keen level editor`;}
  $('level-list').replaceChildren(...[...documents.values()].sort((a,b)=>a.name.localeCompare(b.name)).map(d=>{
    const tab=make('button','',d.name.replace(/^LEVEL|\.CK1$/g,'')),dirty=d===current?dirtyCache:d.dirty;
    tab.setAttribute('role','tab');tab.setAttribute('aria-selected',d===current);tab.title=`${d.name} · ${d.level.width} × ${d.level.height}${d.name==='LEVEL80.CK1'?' · World map':''}${dirty?' · Unsaved changes':''}`;
    if(dirty)tab.append(make('span','dot'));tab.addEventListener('click',()=>{if(d!==current)openDocument(d.name);});return tab;}));
  $('level-list').querySelector('[aria-selected=true]')?.scrollIntoView({block:'nearest',inline:'nearest'});
  $('undo').title=doc?.undoStack.length?`Undo ${doc.undoStack.at(-1).label} (Ctrl/⌘ Z)`:'Undo (Ctrl/⌘ Z)';$('redo').title=doc?.redoStack.length?`Redo ${doc.redoStack.at(-1).label} (Ctrl/⌘ Shift Z)`:'Redo (Ctrl/⌘ Shift Z)';
}
function openDocument(name) {finishDrag();if(current)current.camera={...camera,zoom};current=documents.get(name);if(!current)return;selection=null;hover=null;cursor={x:0,y:0};pasting=false;dirtyCache=current.dirty;camera=current.camera?{x:current.camera.x,y:current.camera.y}:{x:0,y:0};if(current.camera){zoom=current.camera.zoom;showZoom();}miniDirty=true;updateDocumentUI();updateSelection();renderPalette();renderSelected();inspect(cursor);validate();if(!current.camera)fit();else clampCamera();scheduleDraw();scheduleSave();message(isWorld()?'World map: object IDs 1–16 are level entrances. Other markers are kept as numbers.':'Ready to edit. Right-click to pick a tile; hold Space to pan.');}
function validate() {
  const node=$('validation');node.replaceChildren();if(!current){node.textContent='Open a level to check its layout.';return;}
  const notes=checkLevel(current.level,{name:current.name,tileInfo,tileCount:graphics?.tiles.length||0});
  if(!graphics)notes.unshift({kind:'warning',text:'Load the graphics files to see tiles and check IDs.'});
  for(const {kind,text,cells}of notes){const p=make('p',kind,`${kind==='ok'?'✓':kind==='error'?'✕':'◈'} ${text}`);
    if(cells?.length){const c=cells[0];p.append(' ',make('small','',`Show ${c.x}, ${c.y}${cells.length>1?` (1 of ${cells.length}${cells.length>=50?'+':''})`:''}`));p.setAttribute('role','button');p.tabIndex=0;p.title='Move the cursor to this cell';const show=()=>goTo(c.x,c.y);p.addEventListener('click',show);p.addEventListener('keydown',e=>{if(e.key==='Enter'||e.key===' '){e.preventDefault();show();}});}
    node.append(p);}
}
function clearRegion(){if(!current||!selection)return;current.begin('Clear selection');for(let y=selection.y;y<selection.y+selection.height;y++)for(let x=selection.x;x<selection.x+selection.width;x++)current.set(layer,x,y,layer==='tiles'?eraseTile:0);if(current.commit())afterEdit('Cleared the selection on the active layer.');}
function copySelection(cut=false){if(!current||!selection){message('Use Select (S) to mark an area first.');return;}clipboard=copyRegion(current.level,selection);updateSelection();if(cut){current.begin('Cut selection');for(const l of ['tiles','objects'])for(let y=selection.y;y<selection.y+selection.height;y++)for(let x=selection.x;x<selection.x+selection.width;x++)current.set(l,x,y,l==='tiles'?eraseTile:0);current.commit();afterEdit();}message(`${cut?'Cut':'Copied'} ${clipboard.width} × ${clipboard.height} cells, including both layers.`);}
function startPaste(){if(!clipboard){message('Copy a selected area first.');return;}finishDrag();pasting=true;$('paste-hint').hidden=false;viewport.focus();scheduleDraw();}
function flipSelection(vertical=false){if(!selection||!current)return;const region=copyRegion(current.level,selection);for(const l of ['tiles','objects']){const original=region[l].slice();for(let y=0;y<region.height;y++)for(let x=0;x<region.width;x++)region[l][y*region.width+x]=original[(vertical?region.height-1-y:y)*region.width+(vertical?x:region.width-1-x)];}current.paste(region,selection.x,selection.y,undefined,'Flip selection');afterEdit(`Selection flipped ${vertical?'vertically':'horizontally'}.`);}
function download(){if(!current)return;finishDrag();try{const bytes=writeLevel(current.level),blob=new Blob([bytes],{type:'application/octet-stream'}),url=URL.createObjectURL(blob),link=make('a');link.href=url;link.download=current.name;document.body.append(link);link.click();link.remove();setTimeout(()=>URL.revokeObjectURL(url),1000);current.markSaved();dirtyCache=false;updateDocumentUI();scheduleSave();message(`Downloaded ${current.name}. Copy it into a game folder to use it; the original here was not overwritten.`);}catch(e){message(`Could not export: ${e.message}`,true);}}
async function playtest(){if(!current)return;finishDrag();if(!isPlayable(current.name)){message('Only LEVEL01–16 and the LEVEL80 world map can be play-tested.',true);return;}let bytes;try{bytes=writeLevel(current.level);}catch(e){message(`Could not write ${current.name} for play-testing: ${e.message}`,true);return;}
  // Open (or find) the named tab during the click, so popup blockers allow it; navigate once the level is stored.
  const name=current.name,errors=checkLevel(current.level,{name,tileInfo,tileCount:graphics?.tiles.length||0}).filter(n=>n.kind==='error').length,tab=window.open('','keen-playtest');
  if(!tab){message('The browser blocked the play-test tab. Allow pop-ups for this page and try again.',true);return;}
  try{await setPlaytest({name,bytes},files);tab.location.href=new URL('./game.html?playtest=1',location.href).href;tab.focus();message(`Play-testing ${name} in the game tab.${errors?` The level check found ${errors} ${errors===1?'error':'errors'}.`:''}`,!!errors);}catch(e){message(`Could not hand ${name} to the game: ${e.message}`,true);}}
function exportPack(){finishDrag();const docs=[...documents.values()].filter(d=>isPackLevel(d.name)).sort((a,b)=>a.name.localeCompare(b.name)),entries=[],errors=[];if(!docs.length){message('Open LEVEL01–16, 80, 81 or 90 to export a level pack.',true);return;}
  for(const d of docs)try{entries.push([d.name,writeLevel(d.level)]);}catch(e){errors.push(`${d.name}: ${e.message}`);}
  if(errors.length){message(`Could not export the pack: ${errors.join(' · ')}`,true);return;}
  offerDownload('keen-levels.zip',writeZip(entries),'application/zip');for(const d of docs)d.markSaved();dirtyCache=current?.dirty||false;updateDocumentUI();scheduleSave();const skipped=[...documents.keys()].filter(n=>!isPackLevel(n));
  message(`Downloaded keen-levels.zip with ${entries.length} ${entries.length===1?'level':'levels'}. Open it in the game to play them.${skipped.length?` Not included (the game never loads them): ${skipped.join(', ')}.`:''}`);}
function openSettings(mode='new'){finishDrag();settingsMode=mode;$('settings-title').textContent=mode==='new'?'Create a new level':'Resize this level';$('settings-description').textContent=mode==='new'?'Start with a blank canvas, then build your world.':'Existing content stays at the chosen anchor. Cropped content can be restored with Undo.';$('file-name').disabled=mode==='resize';$('anchor-label').hidden=mode==='new';$('settings-submit').textContent=mode==='new'?'Create level':'Resize level';$('settings-error').textContent='';$('level-width').value=mode==='resize'?current.level.width:64;$('level-height').value=mode==='resize'?current.level.height:32;$('background-tile').value=eraseTile;
  let n=17;while(documents.has(`LEVEL${String(n).padStart(2,'0')}.CK1`)&&n<99)n++;$('file-name').value=mode==='resize'?current.name:`LEVEL${String(n).padStart(2,'0')}.CK1`;$('settings').showModal();}
$('settings-form').addEventListener('submit',event=>{event.preventDefault();try{const w=Number($('level-width').value),h=Number($('level-height').value),fill=Number($('background-tile').value);if(!Number.isInteger(fill)||fill<0||fill>65535)throw new Error('Choose a valid background tile.');if(settingsMode==='new'){const name=$('file-name').value.toUpperCase();if(!/^LEVEL\d{2}\.CK1$/.test(name))throw new Error('Use a filename like LEVEL17.CK1.');if(documents.has(name))throw new Error('That level is already open. Choose another file number.');const doc=new LevelDocument(name,blankLevel(w,h,fill));doc.saved=new Uint8Array(0);documents.set(name,doc);openDocument(name);}else{current.replace(resizeLevel(current.level,w,h,fill,$('resize-anchor').value));selection=null;fit();afterEdit('Level resized. Undo can restore cropped content.');}$('settings').close();}catch(e){$('settings-error').textContent=e.message;}});
function goTo(x,y){if(!current)return;cursor={x:Math.max(0,Math.min(current.level.width-1,x)),y:Math.max(0,Math.min(current.level.height-1,y))};camera.x=cursor.x-viewport.clientWidth/cellSize()/2+.5;camera.y=cursor.y-viewport.clientHeight/cellSize()/2+.5;clampCamera();inspect(cursor);hover=null;viewport.focus();scheduleDraw();}
$('goto-form').addEventListener('submit',e=>{e.preventDefault();goTo(Number($('goto-x').value),Number($('goto-y').value));$('goto-dialog').close();viewport.focus();});
$('apply-cell').addEventListener('click',()=>{if(!current)return;const tile=Number($('cell-tile').value),object=Number($('cell-object').value);if(![tile,object].every(n=>Number.isInteger(n)&&n>=0&&n<=65535)){message('Cell IDs must be whole numbers from 0 to 65535.',true);return;}current.begin('Edit cell');current.set('tiles',cursor.x,cursor.y,tile);current.set('objects',cursor.x,cursor.y,object);if(current.commit())afterEdit('Cell updated.');});
function ensureCursorVisible(){const w=viewport.clientWidth/cellSize(),h=viewport.clientHeight/cellSize();if(cursor.x<camera.x)camera.x=cursor.x;if(cursor.x+1>camera.x+w)camera.x=cursor.x+1-w;if(cursor.y<camera.y)camera.y=cursor.y;if(cursor.y+1>camera.y+h)camera.y=cursor.y+1-h;clampCamera();}
document.addEventListener('keydown',e=>{
  if(document.querySelector('dialog[open]')||['INPUT','TEXTAREA','SELECT'].includes(document.activeElement?.tagName))return;
  const command=e.ctrlKey||e.metaKey,key=e.key.toLowerCase();
  if(command){if(key==='s'){e.preventDefault();download();}else if(key==='enter'){e.preventDefault();playtest();}else if(key==='z'||key==='y'){e.preventDefault();finishDrag();if(current&&(key==='y'||e.shiftKey?current.redo():current.undo()))afterEdit();}else if(key==='c'&&selection){e.preventDefault();copySelection();}else if(key==='x'&&selection){e.preventDefault();copySelection(true);}else if(key==='v'&&clipboard){e.preventDefault();startPaste();}return;}
  if(key===' '&&document.activeElement===viewport){e.preventDefault();spaceHeld=true;viewport.classList.add('space-pan');return;}
  if(key==='escape'){$('details-panel').classList.remove('drawer-open');$('toggle-details').setAttribute('aria-expanded','false');finishDrag(true);pasting=false;selection=null;$('paste-hint').hidden=true;updateSelection();scheduleDraw();return;}
  const tools={b:'brush',e:'erase',f:'fill',r:'rectangle',s:'select',i:'pick',h:'pan'};if(tools[key]){e.preventDefault();setTool(tools[key]);return;}
  if(key==='g'){$('show-grid').checked=!$('show-grid').checked;scheduleDraw();}
  else if(key==='o'){$('show-objects').checked=!$('show-objects').checked;scheduleDraw();}
  else if(key==='c'&&tileInfo){$('show-solid').checked=!$('show-solid').checked;scheduleDraw();}
  else if(key==='?'){$('help-dialog').showModal();}
  else if(key==='+'||key==='='){e.preventDefault();stepZoom(1);}else if(key==='-'){e.preventDefault();stepZoom(-1);}else if(key==='0'){e.preventDefault();fit();}
  else if(key==='tab'&&document.activeElement===viewport){e.preventDefault();setLayer(layer==='tiles'?'objects':'tiles');}
  else if((key==='delete'||key==='backspace')&&selection){e.preventDefault();clearRegion();}
  else if(current&&document.activeElement===viewport&&['arrowleft','arrowright','arrowup','arrowdown','enter'].includes(key)){e.preventDefault();if(key==='enter'){if(pasting&&clipboard){current.paste(clipboard,cursor.x,cursor.y);pasting=false;$('paste-hint').hidden=true;afterEdit('Pasted selection.');}else if(tool==='fill'){current.fill(layer,cursor.x,cursor.y,picked());afterEdit();}else{current.begin('Keyboard paint');paint(cursor,tool==='erase');if(current.commit())afterEdit();}}else{const step=e.shiftKey?8:1;cursor.x=Math.max(0,Math.min(current.level.width-1,cursor.x+(key==='arrowleft'?-step:key==='arrowright'?step:0)));cursor.y=Math.max(0,Math.min(current.level.height-1,cursor.y+(key==='arrowup'?-step:key==='arrowdown'?step:0)));hover=null;inspect(cursor);ensureCursorVisible();scheduleDraw();}}
});
document.addEventListener('keyup',e=>{if(e.key===' '){spaceHeld=false;viewport.classList.remove('space-pan');scheduleDraw();}});
window.addEventListener('blur',()=>{spaceHeld=false;viewport.classList.remove('space-pan');finishDrag();});
window.addEventListener('beforeunload',e=>{if([...documents.values()].some(d=>d.dirty)){e.preventDefault();e.returnValue='';}});

async function openDB(){return new Promise((resolve,reject)=>{const request=indexedDB.open('keen-level-studio',1);request.onupgradeneeded=()=>request.result.createObjectStore('workspace');request.onsuccess=()=>resolve(request.result);request.onerror=()=>reject(request.error);});}
async function dbRead(){return new Promise((resolve,reject)=>{const r=database.transaction('workspace').objectStore('workspace').get('draft');r.onsuccess=()=>resolve(r.result);r.onerror=()=>reject(r.error);});}
async function saveDraft(){if(!database||!storageOK)return;try{const data={version:1,files:[...files].filter(([name])=>isSupport(name)),documents:[...documents.values()].map(d=>d.serialize()),active:current?.name,favorites:[...favorites],recent};await new Promise((resolve,reject)=>{const tx=database.transaction('workspace','readwrite');tx.objectStore('workspace').put(data,'draft');tx.oncomplete=resolve;tx.onerror=()=>reject(tx.error);});if(current)$('draft-state').textContent=dirtyCache?'Unsaved changes · draft kept':'No changes';}catch(e){storageOK=false;$('draft-state').textContent='Draft storage unavailable · Download to save';message('The browser could not store the draft. Download your level to keep your edits.',true);}}
function scheduleSave(){clearTimeout(saveTimer);saveTimer=setTimeout(saveDraft,600);}
async function initialize(){try{database=await openDB();const state=await dbRead();if(state?.version===1){files=new Map(state.files);favorites=new Set(state.favorites);recent=state.recent||[];for(const data of state.documents)try{documents.set(data.name,LevelDocument.restore(data));}catch{}if(files.has('EGAHEAD.CK1'))try{setGraphics(readGraphics(files));}catch{}if(documents.size){openDocument(documents.has(state.active)?state.active:documents.keys().next().value);message('Restored your locally saved workspace. Original game files have not been changed.');}}}catch{storageOK=false;message('Local draft storage is unavailable. Download your edits to keep them.',true);}loaded=true;if(import.meta.env.DEV)await loadLocal();else{renderPalette();renderSelected();}}
async function addFiles(entries,replace=false){
  const errors=[],kept=[];let first=null,reopen=null;
  // Files the user adds (a level pack, say) replace open levels without unsaved changes; automatic loading never does.
  for(const [name,bytes]of entries){files.set(name.toUpperCase(),bytes);if(/^LEVEL\d{2}\.CK1$/i.test(name)){const upper=name.toUpperCase(),old=documents.get(upper);if(old&&(!replace||old.dirty)){if(replace)kept.push(upper);continue;}try{const doc=new LevelDocument(upper,readLevel(bytes));if(old&&doc.saved.length===old.saved.length&&doc.saved.every((n,i)=>n===old.saved[i]))continue;documents.set(upper,doc);first??=upper;if(old&&old===current)reopen=upper;}catch(e){errors.push(`${name}: ${e.message}`);}}}
  if(files.has('EGAHEAD.CK1')&&files.has('EGALATCH.CK1')&&files.has('EGASPRIT.CK1'))try{setGraphics(readGraphics(files));for(const d of documents.values())d.mini=null;miniDirty=true;}catch(e){errors.push(`Graphics: ${e.message}`);}
  else if([...files.keys()].some(n=>n.startsWith('EGA')))errors.push('For the tile palette, choose EGAHEAD.CK1, EGALATCH.CK1, and EGASPRIT.CK1 together.');
  if(reopen){current=null;openDocument(reopen);}else if(!current&&documents.size)openDocument(first||documents.keys().next().value);else{updateDocumentUI();renderPalette();renderSelected();validate();scheduleDraw();}
  scheduleSave();if(kept.length)errors.push(`Kept your unsaved ${kept.join(', ')}; download or undo the changes, then add the file again to replace ${kept.length===1?'it':'them'}`);if(errors.length)message(errors.join(' · '),true);else if(first)message(`Opened ${documents.size} levels. Changes are saved as local drafts; download when ready.`);else if(graphics)message('Game graphics loaded. Your current drafts were preserved.');
}
async function loadLocal(){const version=++importGeneration;try{const response=await fetch(`${import.meta.env.BASE_URL}__local_game/`);if(!response.ok||!response.headers.get('content-type')?.includes('application/json'))return;const names=(await response.json()).filter(n=>/^((EGA(HEAD|LATCH|SPRIT)|LEVEL\d{2})\.CK1|KEEN\d\.EXE)$/i.test(n));const entries=await Promise.all(names.map(async name=>{const res=await fetch(`${import.meta.env.BASE_URL}__local_game/${encodeURIComponent(name)}`);if(!res.ok)throw new Error(`Could not read ${name}`);return[name,new Uint8Array(await res.arrayBuffer())];}));if(version===importGeneration)await addFiles(entries);}catch(e){message(`Automatic loading is unavailable: ${e.message}. Choose game files instead.`,true);}}
const gameFile=name=>/\.(CK1|EXE)$/i.test(name);
async function importFiles(list,drop=null){++importGeneration;try{const entries=drop?await readDrop(drop):await readFileList([...list].filter(f=>/\.(CK1|EXE|ZIP)$/i.test(f.name)));const usable=entries.filter(([n])=>gameFile(n));if(!usable.length){message('No game files found. Choose .CK1 or .EXE files, a game folder, or a .zip level pack.',true);return;}await addFiles(usable,true);}catch(e){message(`Could not open files: ${e.message}`,true);}}
$('files').addEventListener('change',e=>{importFiles(e.target.files);e.target.value='';});$('folder').addEventListener('change',e=>{importFiles(e.target.files);e.target.value='';});
for(const id of ['import'])$(id).addEventListener('click',()=>$('files').click());for(const id of ['open-folder','welcome-open'])$(id).addEventListener('click',()=>$('folder').click());
for(const id of ['new-level','welcome-new'])$(id).addEventListener('click',()=>openSettings());$('resize').addEventListener('click',()=>openSettings('resize'));
$('export').addEventListener('click',download);$('playtest').addEventListener('click',playtest);$('export-pack').addEventListener('click',exportPack);
$('undo').addEventListener('click',()=>{finishDrag();if(current?.undo())afterEdit();});$('redo').addEventListener('click',()=>{if(current?.redo())afterEdit();});
for(const b of document.querySelectorAll('[data-tool]'))b.addEventListener('click',()=>setTool(b.dataset.tool));
for(const id of ['tiles-tab','tile-layer'])$(id).addEventListener('click',()=>setLayer('tiles'));for(const id of ['objects-tab','object-layer'])$(id).addEventListener('click',()=>setLayer('objects'));
$('palette-search').addEventListener('input',renderPalette);$('used-only').addEventListener('change',renderPalette);$('favorite-filter').addEventListener('click',()=>{favoritesOnly=!favoritesOnly;$('favorite-filter').setAttribute('aria-pressed',favoritesOnly);$('favorite-filter').textContent=favoritesOnly?'★':'☆';renderPalette();});$('favorite-selected').addEventListener('click',()=>toggleFavorite(`${layer}:${picked()}`));
$('erase-tile').addEventListener('change',()=>{const n=Number($('erase-tile').value);if(Number.isInteger(n)&&n>=0&&n<=(graphics?.tiles.length-1||65535))eraseTile=n;else $('erase-tile').value=eraseTile;});
$('palette-kind').addEventListener('change',renderPalette);
for(const id of ['show-grid','show-objects','show-solid','brush-size'])$(id).addEventListener('change',scheduleDraw);
$('zoom').addEventListener('change',e=>{if(e.target.value!=='custom')setZoom(Number(e.target.value));});$('zoom-in').addEventListener('click',()=>stepZoom(1));$('zoom-out').addEventListener('click',()=>stepZoom(-1));$('fit').addEventListener('click',fit);
$('copy').addEventListener('click',()=>copySelection());$('cut').addEventListener('click',()=>copySelection(true));$('paste').addEventListener('click',startPaste);$('flip-h').addEventListener('click',()=>flipSelection());$('flip-v').addEventListener('click',()=>flipSelection(true));$('clear-selection').addEventListener('click',()=>{selection=null;updateSelection();scheduleDraw();});$('check').addEventListener('click',validate);
$('help').addEventListener('click',()=>$('help-dialog').showModal());$('go-to').addEventListener('click',()=>{if(!current)return;$('goto-x').value=cursor.x;$('goto-y').value=cursor.y;$('goto-x').max=current.level.width-1;$('goto-y').max=current.level.height-1;$('goto-dialog').showModal();});
for(const b of document.querySelectorAll('[data-close]'))b.addEventListener('click',()=>$(b.dataset.close).close());
document.addEventListener('dragover',e=>e.preventDefault());document.addEventListener('drop',e=>{e.preventDefault();if(e.dataTransfer.files.length)importFiles(e.dataTransfer.files,e.dataTransfer);});
hydrate();viewport.dataset.tool=tool;showZoom();initialize();

$('toggle-details').addEventListener('click',()=>{const open=$('details-panel').classList.toggle('drawer-open');$('toggle-details').setAttribute('aria-expanded',String(open));if(open)drawMinimap();});
$('close-details').addEventListener('click',()=>{$('details-panel').classList.remove('drawer-open');$('toggle-details').setAttribute('aria-expanded','false');$('toggle-details').focus();});

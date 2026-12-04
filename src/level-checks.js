// Level checks for the editor. Pure: no DOM, so they can be tested in Node.
//
// Every check here follows from what KEEN1.EXE does (docs/keen1-re-notes.md):
// - FUN_162c spawns objects 1-10 and 255 (Keen) from the object plane and
//   ignores every other value.
// - FUN_4378 gives tile behaviours their meaning: 2-5 keycard doors, 17 the
//   exit, 18-21 the keycards that open doors 2-5.
// There is no check for open map edges: FUN_33e1 keeps Keen two tiles from the
// left and top edges and three from the right one, and the original levels
// themselves leave their outer rows open. Only falling below the last row
// kills Keen, and telling whether he can get there needs his jump physics.
// - FUN_8110 finds each world-map entrance by the first cell carrying its code;
//   only that cell (or its 2x2 block) is marked done.

/** Object numbers the game spawns in a level (FUN_162c). */
export const objectNames = { 0:'Clear object',1:'Yorp',2:'Garg',3:'Vorticon',4:'Butler robot',5:'Tank robot',6:'Ice launcher 1',7:'Ice launcher 2',8:'Ice launcher 3',9:'Ice launcher 4',10:'Falling block',255:'Keen start' };

export const isRegularLevel = name => /^LEVEL(0[1-9]|1[0-6])\.CK1$/i.test(name || '');
export const isWorldMap = name => /^LEVEL80\.CK1$/i.test(name || '');
const isScene = name => /^LEVEL(81|90)\.CK1$/i.test(name || ''); // finale and title backdrops: no Keen

const DOOR = { 2: 'yellow', 3: 'red', 4: 'green', 5: 'blue' }; // keycards 18-21 open doors 2-5 (a904..a90a)
const EXIT = 17, KEYCARD = 18, MAP_SHIP = 0x14, MAP_START = 0xff;
const MAX_CELLS = 50; // cells kept per note, enough to jump to and count

/**
 * Check a level. `level` is { width, height, tiles, objects }; `tileInfo` is
 * the per-tile array read from KEEN1.EXE ({ behaviour, top, right, bottom, left })
 * or null; `tileCount` the number of tiles in the graphics, or 0 if unknown.
 * Returns notes { kind: 'error'|'warning'|'ok', text, cells? }.
 */
export function checkLevel(level, { name = '', tileInfo = null, tileCount = 0 } = {}) {
  const { width: w, height: h, tiles, objects } = level, notes = [];
  const note = (kind, text, cells) => notes.push(cells?.length ? { kind, text, cells: cells.slice(0, MAX_CELLS) } : { kind, text });
  const at = i => ({ x: i % w, y: Math.floor(i / w) });
  const cellsWhere = (plane, test) => { const out = []; for (let i = 0; i < plane.length; i++) if (test(plane[i], i)) out.push(at(i)); return out; };
  const plural = (n, one, many = `${one}s`) => `${n} ${n === 1 ? one : many}`;
  const info = id => tileInfo?.[id];
  const behaviour = id => info(id)?.behaviour ?? 0;
  const solidAll = id => { const t = info(id); return !!t && !!(t.top && t.right && t.bottom && t.left); };
  const world = isWorldMap(name), regular = isRegularLevel(name), scene = isScene(name);

  if (tileCount) {
    const cells = cellsWhere(tiles, n => n >= tileCount);
    if (cells.length) note('warning', `${plural(cells.length, 'cell uses', 'cells use')} tile numbers the graphics do not have. They are kept as they are.`, cells);
  }

  // Keen's start (object 255; on the world map, info code 0xFF found by FUN_9026).
  const starts = cellsWhere(objects, n => n === 255);
  if (!scene) {
    if (!starts.length) note('error', world ? 'No Keen start (object 255): a new game has nowhere to put Keen on the map.' : 'No Keen start (object 255): Keen has nowhere to begin.');
    else if (starts.length > 1) note('error', `${starts.length} Keen starts (object 255). The game uses only one of them.`, starts);
  }

  if (world) {
    // Map codes (FUN_a838/FUN_abc2): 1-16 level entrances (bit 15 = gate half), 0x14 the ship, bit 0x20 teleporters, 0xFF start.
    const odd = cellsWhere(objects, n => { const code = n & 0x7fff; return n !== 0 && n !== MAP_START && !(code >= 1 && code <= 16) && code !== MAP_SHIP && !(code & 0x20); });
    if (odd.length) note('warning', `${plural(odd.length, 'map cell has', 'map cells have')} a code that is no level entrance (1–16), ship (20), teleporter or start (255). Entering one makes the game load LEVEL${String(objects[odd[0].y * w + odd[0].x] & 0xff).padStart(2, '0')}.CK1.`, odd);
    const first = new Map(), missing = [], duplicated = [];
    for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) {
      const code = objects[y * w + x] & 0x7fff;
      if (code < 1 || code > 16) continue;
      if (!first.has(code)) { first.set(code, { x, y, wide: x + 1 < w && (objects[y * w + x + 1] & 0x7fff) === code }); continue; }
      const f = first.get(code), inBlock = f.wide && y + 1 < h ? x - f.x >= 0 && x - f.x <= 1 && y - f.y >= 0 && y - f.y <= 1 : false;
      if (!inBlock) duplicated.push({ code, x, y });
    }
    for (let code = 1; code <= 16; code++) if (!first.has(code)) missing.push(code);
    if (missing.length) note('error', `No entrance for ${missing.length === 1 ? 'level' : 'levels'} ${missing.join(', ')}: ${missing.length === 1 ? 'it' : 'they'} cannot be played from this map.`);
    const dupCodes = [...new Set(duplicated.map(d => d.code))].sort((a, b) => a - b);
    if (dupCodes.length) note('warning', `${dupCodes.length === 1 ? 'Level' : 'Levels'} ${dupCodes.join(', ')} ${dupCodes.length === 1 ? 'has' : 'have'} entrance cells in more than one place. Only the first one (and the 2 × 2 block it starts) is marked done.`, duplicated.map(({ x, y }) => ({ x, y })));
  } else if (!scene) {
    const unknown = cellsWhere(objects, n => n !== 0 && !(n in objectNames));
    if (unknown.length) note('warning', `${plural(unknown.length, 'object uses an unknown number', 'objects use unknown numbers')} (${[...new Set(unknown.map(c => objects[c.y * w + c.x]))].slice(0, 6).join(', ')}). The game ignores them.`, unknown);
  }

  if (tileInfo && !world && !scene) {
    // clip_move (FUN_2d0b) never pushes an object out of a solid tile it already overlaps.
    // Keen spawns half a tile lower (y + 0x800) and is 1.5 tiles tall, so his cell and the one below count.
    const stuck = cellsWhere(objects, (n, i) => ((n >= 1 && n <= 5) && solidAll(tiles[i])) || (n === 255 && (solidAll(tiles[i]) || (i + w < tiles.length && solidAll(tiles[i + w])))));
    if (stuck.length) note('warning', `${plural(stuck.length, 'object starts', 'objects start')} inside a solid tile. The game does not push objects out of walls.`, stuck);

    if (regular && !tiles.some(n => behaviour(n) === EXIT)) note('error', 'No exit door (tile behaviour 17): the level cannot be finished.');

    for (const [door, colour] of Object.entries(DOOR)) {
      const card = Number(door) - 2 + KEYCARD;
      const doors = cellsWhere(tiles, n => behaviour(n) === Number(door)), cards = cellsWhere(tiles, n => behaviour(n) === card);
      if (doors.length && !cards.length) note('error', `${colour[0].toUpperCase() + colour.slice(1)} door without a ${colour} keycard: it can never be opened.`, doors);
      if (cards.length && !doors.length) note('warning', `${colour[0].toUpperCase() + colour.slice(1)} keycard without a ${colour} door.`, cards);
    }

  } else if (!tileInfo && !scene) {
    note('warning', 'Add KEEN1.EXE to check exits, doors, keycards and objects in walls.');
  }

  if (!world && objects.filter(n => n > 0 && n <= 10).length > 65) note('warning', 'Many actors are placed. The original game has limited sprite slots.');
  if (!notes.some(n => n.kind !== 'ok')) note('ok', 'No problems found. Both layers will be saved.');
  return notes;
}

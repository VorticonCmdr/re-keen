// Browser storage and file helpers shared by the game page and the editor.
//
// - Game files the player picked are kept in IndexedDB, so the game starts
//   without the dev server and without asking again.
// - A level pack (LEVELnn.CK1 files, usually as one .zip) replaces levels in
//   the game until it is removed.
// - The editor hands a level to the game for play-testing through IndexedDB.
//
// Nothing here is sent anywhere: it all stays in this browser.

const DB_NAME = 'keen1-game';
const STORE = 'kv';

let dbPromise = null;
function db() {
  dbPromise ??= new Promise((resolve, reject) => {
    const request = indexedDB.open(DB_NAME, 1);
    request.onupgradeneeded = () => request.result.createObjectStore(STORE);
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => reject(request.error);
  });
  return dbPromise;
}

async function get(key) {
  const database = await db();
  return new Promise((resolve, reject) => {
    const r = database.transaction(STORE).objectStore(STORE).get(key);
    r.onsuccess = () => resolve(r.result);
    r.onerror = () => reject(r.error);
  });
}

async function put(key, value) {
  const database = await db();
  return new Promise((resolve, reject) => {
    const tx = database.transaction(STORE, 'readwrite');
    if (value === undefined) tx.objectStore(STORE).delete(key);
    else tx.objectStore(STORE).put(value, key);
    tx.oncomplete = () => resolve();
    tx.onerror = () => reject(tx.error);
  });
}

const toMap = (entries) => new Map((entries || []).map(([n, b]) => [n.toUpperCase(), b]));

/** The game files the player picked earlier, as a Map of upper-case name to bytes, or null. */
export async function getGameFiles() {
  const entries = await get('files');
  return entries?.length ? toMap(entries) : null;
}

/** Remember the player's game files (a Map or [name, bytes] list). */
export async function setGameFiles(files) {
  await put('files', [...files].map(([n, b]) => [n.toUpperCase(), b]));
}

export async function clearGameFiles() {
  await put('files', undefined);
}

/** The active level pack: { name, files: Map } or null. */
export async function getPack() {
  const pack = await get('pack');
  return pack ? { name: pack.name, files: toMap(pack.files) } : null;
}

/** Make `files` (LEVELnn.CK1 entries) the active level pack. */
export async function setPack(name, files) {
  await put('pack', { name, files: [...files].map(([n, b]) => [n.toUpperCase(), b]) });
}

export async function clearPack() {
  await put('pack', undefined);
}

/**
 * Hand a level to the game for play-testing.
 * `level` is { name: 'LEVELnn.CK1', bytes }, `files` the editor's other game
 * files (used when the game has no files of its own).
 */
export async function setPlaytest(level, files = []) {
  await put('playtest', { name: level.name.toUpperCase(), bytes: level.bytes, files: [...files], at: Date.now() });
}

/** The level handed over for play-testing: { name, bytes, files: Map, at } or null. */
export async function getPlaytest() {
  const p = await get('playtest');
  return p ? { ...p, files: toMap(p.files) } : null;
}

// --- level packs -----------------------------------------------------------

/** Whether `name` is a level file a pack may carry (LEVEL01–16, 80, 81, 90). */
export const isPackLevel = (name) => /^LEVEL(0[1-9]|1[0-6]|8[01]|90)\.CK1$/i.test(name);

/** Keep the level files of a list of [name, bytes] entries. */
export function packLevels(entries) {
  return new Map([...entries].filter(([n]) => isPackLevel(baseName(n))).map(([n, b]) => [baseName(n).toUpperCase(), b]));
}

const baseName = (path) => path.split(/[\\/]/).pop();

// --- zip (store and deflate) -------------------------------------------------

const CRC_TABLE = (() => {
  const t = new Uint32Array(256);
  for (let n = 0; n < 256; n++) {
    let c = n;
    for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
    t[n] = c >>> 0;
  }
  return t;
})();

export function crc32(bytes) {
  let c = 0xffffffff;
  for (const b of bytes) c = CRC_TABLE[(c ^ b) & 0xff] ^ (c >>> 8);
  return (c ^ 0xffffffff) >>> 0;
}

/** Build an uncompressed .zip from [name, bytes] entries. */
export function writeZip(entries) {
  const enc = new TextEncoder();
  const parts = [], central = [];
  let offset = 0;
  for (const [name, bytes] of entries) {
    const nameBytes = enc.encode(name), crc = crc32(bytes);
    const local = new Uint8Array(30 + nameBytes.length), l = new DataView(local.buffer);
    l.setUint32(0, 0x04034b50, true); l.setUint16(4, 20, true); l.setUint16(8, 0, true);
    l.setUint16(10, 0, true); l.setUint16(12, 0x21, true); // 1980-01-01
    l.setUint32(14, crc, true); l.setUint32(18, bytes.length, true); l.setUint32(22, bytes.length, true);
    l.setUint16(26, nameBytes.length, true);
    local.set(nameBytes, 30);
    const dir = new Uint8Array(46 + nameBytes.length), d = new DataView(dir.buffer);
    d.setUint32(0, 0x02014b50, true); d.setUint16(4, 20, true); d.setUint16(6, 20, true);
    d.setUint16(12, 0, true); d.setUint16(14, 0x21, true);
    d.setUint32(16, crc, true); d.setUint32(20, bytes.length, true); d.setUint32(24, bytes.length, true);
    d.setUint16(28, nameBytes.length, true); d.setUint32(42, offset, true);
    dir.set(nameBytes, 46);
    parts.push(local, bytes);
    central.push(dir);
    offset += local.length + bytes.length;
  }
  const dirSize = central.reduce((n, c) => n + c.length, 0);
  const end = new Uint8Array(22), e = new DataView(end.buffer);
  e.setUint32(0, 0x06054b50, true); e.setUint16(8, entries.length, true); e.setUint16(10, entries.length, true);
  e.setUint32(12, dirSize, true); e.setUint32(16, offset, true);
  const out = new Uint8Array(offset + dirSize + 22);
  let at = 0;
  for (const p of [...parts, ...central, end]) { out.set(p, at); at += p.length; }
  return out;
}

/** Read a .zip's files as [name, bytes] entries (stored or deflated). */
export async function readZip(bytes) {
  const v = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  let end = -1;
  for (let i = bytes.length - 22; i >= Math.max(0, bytes.length - 65557); i--) {
    if (v.getUint32(i, true) === 0x06054b50) { end = i; break; }
  }
  if (end < 0) throw new Error('not a zip file');
  const count = v.getUint16(end + 10, true);
  let p = v.getUint32(end + 16, true);
  const dec = new TextDecoder(), out = [];
  for (let i = 0; i < count; i++) {
    if (v.getUint32(p, true) !== 0x02014b50) throw new Error('damaged zip directory');
    const method = v.getUint16(p + 10, true), size = v.getUint32(p + 20, true);
    const nameLen = v.getUint16(p + 28, true), extraLen = v.getUint16(p + 30, true), commentLen = v.getUint16(p + 32, true);
    const local = v.getUint32(p + 42, true);
    const name = dec.decode(bytes.subarray(p + 46, p + 46 + nameLen));
    p += 46 + nameLen + extraLen + commentLen;
    if (name.endsWith('/')) continue;
    const start = local + 30 + v.getUint16(local + 26, true) + v.getUint16(local + 28, true);
    const data = bytes.subarray(start, start + size);
    if (method === 0) out.push([name, data.slice()]);
    else if (method === 8) out.push([name, await inflate(data)]);
    else throw new Error(`${name}: unsupported zip compression`);
  }
  return out;
}

async function inflate(data) {
  const stream = new Blob([data]).stream().pipeThrough(new DecompressionStream('deflate-raw'));
  return new Uint8Array(await new Response(stream).arrayBuffer());
}

// --- picking and dropping files --------------------------------------------------

/** Read a FileList (from an <input type=file>) as [name, bytes] entries; zips are unpacked. */
export async function readFileList(list) {
  const out = [];
  for (const file of list) await addFile(out, file.name, new Uint8Array(await file.arrayBuffer()));
  return out;
}

/** Read everything dropped (files and folders) as [name, bytes] entries; zips are unpacked. */
export async function readDrop(dataTransfer) {
  const entries = [...dataTransfer.items].map((i) => i.webkitGetAsEntry?.()).filter(Boolean);
  if (!entries.length) return readFileList(dataTransfer.files);
  const out = [];
  const walk = async (entry) => {
    if (entry.isFile) {
      const file = await new Promise((res, rej) => entry.file(res, rej));
      await addFile(out, file.name, new Uint8Array(await file.arrayBuffer()));
    } else if (entry.isDirectory) {
      const reader = entry.createReader();
      for (;;) {
        const batch = await new Promise((res, rej) => reader.readEntries(res, rej));
        if (!batch.length) break;
        for (const e of batch) await walk(e);
      }
    }
  };
  for (const e of entries) await walk(e);
  return out;
}

async function addFile(out, name, bytes) {
  if (/\.zip$/i.test(name)) {
    for (const [inner, data] of await readZip(bytes)) out.push([baseName(inner), data]);
  } else {
    out.push([baseName(name), bytes]);
  }
}

// --- saved games -------------------------------------------------------------

/** Summarise a 92-byte SAVEDn.CK1. */
export function describeSave(bytes) {
  if (!bytes || bytes.length < 92) return null;
  const v = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const flag = (o) => v.getUint16(o, true) !== 0;
  let levels = 0;
  for (let i = 0; i < 16; i++) if (flag(18 + i * 2)) levels++;
  return {
    parts: [0, 2, 4, 8].filter((o) => flag(o)).length,
    pogo: flag(6),
    levels,
    lives: v.getInt16(50, true),
    ammo: v.getUint16(52, true),
    score: v.getInt32(54, true),
  };
}

/** Offer bytes as a download. */
export function download(name, bytes, type = 'application/octet-stream') {
  const url = URL.createObjectURL(new Blob([bytes], { type }));
  const a = document.createElement('a');
  a.href = url;
  a.download = name;
  document.body.append(a);
  a.click();
  a.remove();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
}

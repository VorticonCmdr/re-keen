import { readGraphics, readLevel, readSounds, decodeRLE, decodePlanar, decodeText, readScores, readSave, cp437 } from './formats.js';
import { readExecutable } from './executable.js';

// All 256 glyphs on one 16 × 16 sheet, composed from the decoded font.
function fontSheet(fonts) {
  const columns = 16, rows = Math.ceil(fonts.length / columns), width = columns * 8, height = rows * 8;
  const rgba = new Uint8ClampedArray(width * height * 4);
  fonts.forEach((glyph, index) => {
    const left = index % columns * 8, top = Math.floor(index / columns) * 8;
    for (let y = 0; y < 8; y++) rgba.set(glyph.rgba.subarray(y * 32, y * 32 + 32), ((top + y) * width + left) * 4);
  });
  return { id: 'sheet', name: 'Font sheet', width, height, rgba, sheet: true };
}
function screenText(screen) {
  const lines = [];
  for (let row = 0; row < screen.rows; row++) {
    let line = '';
    for (let column = 0; column < screen.columns; column++) line += cp437(screen.cells[(row * screen.columns + column) * 2]);
    lines.push(line.replace(/\s+$/, ''));
  }
  return lines.join('\n');
}

export function createCatalog(files) {
  const assets = [], errors = [];
  let graphics = null, tileInfo = null;
  const attempt = (name, fn) => { try { fn(); } catch (error) { errors.push(`${name}: ${error.message}`); } };
  const add = (kind, source, entries) => entries.forEach(entry => assets.push({ ...entry, kind, source, key: `${kind}:${source}:${entry.id ?? entry.name}` }));
  if (files.has('EGAHEAD.CK1')) attempt('Graphics', () => { graphics = readGraphics(files); });
  // The executable is read first so tile properties can accompany each tile.
  const executables = new Map();
  for (const [name, bytes] of files) {
    if (!name.endsWith('.EXE')) continue;
    attempt(name, () => {
      const exe = readExecutable(bytes, graphics?.tiles.length ?? 0);
      executables.set(name, exe);
      tileInfo ??= exe.tileInfo;
      add('Screens', name, exe.screens.map((screen, index) => ({ ...screen, id: index, name: exe.screens.length > 1 ? `Exit screen ${index + 1}` : 'Exit screen', text: screenText(screen), width: screen.columns * 8, height: screen.rows * 16 })));
      if (exe.tileInfo) add('Data', name, [{ name: 'Tile properties', tileInfo: exe.tileInfo }]);
    });
  }
  if (graphics) {
    add('Sprites', 'EGASPRIT.CK1', graphics.sprites);
    add('Pictures', 'EGALATCH.CK1', graphics.bitmaps);
    add('Tiles', 'EGALATCH.CK1', graphics.tiles.map(tile => ({ ...tile, info: tileInfo?.tiles[tile.id] })));
    add('Font', 'EGALATCH.CK1', [fontSheet(graphics.fonts), ...graphics.fonts.map(glyph => ({ ...glyph, name: glyph.id >= 32 && glyph.id < 127 ? `Glyph ${glyph.id} “${String.fromCharCode(glyph.id)}”` : glyph.name }))]);
  }
  for (const [name, bytes] of files) {
    if (/^LEVEL\d+\.CK1$/.test(name)) attempt(name, () => add('Maps', name, [{ name, ...readLevel(bytes) }]));
    else if (/^(FINALE|PREVIEW\d+)\.CK1$/.test(name)) attempt(name, () => {
      const expanded = decodeRLE(bytes);
      add('Pictures', name, [{ name, ...decodePlanar(expanded, { width: 320, height: 200, planeSize: expanded.length / 4 }) }]);
    });
    else if (/^SOUNDS\.CK1$/.test(name)) attempt(name, () => add('Sounds', name, readSounds(bytes)));
    else if (/^(ENDTEXT|HELPTEXT|STORYTXT|PREVIEWS)\.CK1$/.test(name) || name.endsWith('.DIZ')) add('Text', name, [{ name, text: decodeText(bytes) }]);
    else if (name === 'SCORES.CK1') attempt(name, () => add('Data', name, [{ name, scores: readScores(bytes) }]));
    else if (/^SAVED\d+\.CK1$/.test(name)) attempt(name, () => add('Data', name, [{ name, save: readSave(bytes) }]));
    const exe = executables.get(name);
    let note = 'Original file, exactly as supplied.';
    if (exe) {
      const found = [`${exe.screens.length} text screen${exe.screens.length === 1 ? '' : 's'}`, exe.tileInfo ? `properties for ${exe.tileInfo.tiles.length} tiles` : 'no tile properties (load the graphics files too)'];
      note = `DOS executable${exe.release ? `, game version ${exe.release.version} (${exe.release.date})` : ''}. ${exe.mz.packer ? `${exe.mz.packer} ${exe.mz.version} packed; unpacked here to ${exe.image.length.toLocaleString()} bytes.` : 'Not packed.'} Found ${found.join(' and ')}. No bitmap font is stored in this executable: the game draws all text with the EGALATCH font.`;
    } else if (name.endsWith('.EXE')) note = 'DOS executable. It could not be unpacked, so embedded data is unavailable.';
    add('Files', name, [{ name, bytes, note, unpacked: exe?.mz.packer ? exe.image : null }]);
  }
  return { assets, errors, graphics, tileInfo };
}

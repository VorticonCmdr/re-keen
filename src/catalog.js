import { readGraphics, readLevel, readSounds, decodeRLE, decodePlanar, decodeText, readScores, readSave } from './formats.js';

export function createCatalog(files) {
  const assets = [], errors = [];
  let graphics = null;
  const attempt = (name, fn) => { try { fn(); } catch (error) { errors.push(`${name}: ${error.message}`); } };
  const add = (kind, source, entries) => entries.forEach(entry => assets.push({ ...entry, kind, source, key: `${kind}:${source}:${entry.id ?? entry.name}` }));
  if (files.has('EGAHEAD.CK1')) attempt('Graphics', () => {
    graphics = readGraphics(files);
    add('Sprites', 'EGASPRIT.CK1', graphics.sprites);
    add('Pictures', 'EGALATCH.CK1', graphics.bitmaps);
    add('Tiles', 'EGALATCH.CK1', graphics.tiles);
    add('Font', 'EGALATCH.CK1', graphics.fonts);
  });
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
    add('Files', name, [{ name, bytes, note: name.endsWith('.EXE') ? 'DOS executable (PKLite packed in this copy). Embedded tile behavior, monochrome font, and exit screens are not extracted yet.' : 'Original file. Download or inspect the binary bytes.' }]);
  }
  return { assets, errors, graphics };
}

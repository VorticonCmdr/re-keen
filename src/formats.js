// Binary readers for the original Keen 1 data. No browser or rendering dependencies.
const MAX_EXPANDED = 16 * 1024 * 1024;
export const EGA_PALETTE = [
  [0,0,0], [0,0,170], [0,170,0], [0,170,170],
  [170,0,0], [170,0,170], [170,85,0], [170,170,170],
  [85,85,85], [85,85,255], [85,255,85], [85,255,255],
  [255,85,85], [255,85,255], [255,255,85], [255,255,255],
];
function check(condition, message) { if (!condition) throw new Error(message); }
function view(bytes) { return new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength); }
function sizeOf(bytes, alignment = 1) {
  check(bytes.length >= 4, 'Missing expanded-length header');
  const size = view(bytes).getUint32(0, true);
  check(size > 0 && size <= MAX_EXPANDED && size % alignment === 0, 'Invalid expanded length');
  return size;
}
const ascii = (bytes) => String.fromCharCode(...bytes).split('\0')[0].trim();

export function decodeLZW(bytes) {
  const size = sizeOf(bytes);
  check(bytes.length >= 7, 'Truncated LZW header');
  const maxBits = view(bytes).getUint16(4, true);
  check(maxBits >= 9 && maxBits <= 12, 'Unsupported LZW code width');
  const dictionary = Array.from({ length: 1 << maxBits }, (_, i) => i < 256 ? Uint8Array.of(i) : null);
  const output = new Uint8Array(size);
  let bit = 48, width = 9, next = 258, written = 0, previous = null;
  function readCode() {
    check(bit + width <= bytes.length * 8, 'LZW stream is missing its end marker');
    let value = 0;
    for (let i = 0; i < width; i++, bit++) value = (value << 1) | ((bytes[bit >> 3] >> (7 - (bit & 7))) & 1);
    return value;
  }
  for (;;) {
    const code = readCode();
    if (code === 257) break;
    check(code !== 256, 'LZW error marker');
    let entry = dictionary[code];
    if (!entry && previous && code === next) {
      entry = new Uint8Array(previous.length + 1);
      entry.set(previous); entry[previous.length] = previous[0];
    }
    check(entry, `Invalid LZW dictionary reference ${code}`);
    check(written + entry.length <= size, 'LZW output exceeds declared length');
    output.set(entry, written); written += entry.length;
    if (previous && next < dictionary.length) {
      const added = new Uint8Array(previous.length + 1);
      added.set(previous); added[previous.length] = entry[0];
      dictionary[next++] = added;
      if (next === (1 << width) - 1 && width < maxBits) width++;
    }
    previous = entry;
  }
  check(written === size, `LZW length mismatch: ${written} / ${size}`);
  return output;
}

export function decodeRLE(bytes) {
  const output = new Uint8Array(sizeOf(bytes));
  let input = 4, written = 0;
  while (written < output.length) {
    check(input < bytes.length, 'Truncated RLE control');
    const control = bytes[input++];
    const count = control & 128 ? (control & 127) + 1 : control + 3;
    // Original preview files finish with a packet extending into padding.
    // Consume that complete packet but retain only the advertised output.
    const retained = Math.min(count, output.length - written);
    if (control & 128) {
      check(input + count <= bytes.length, 'Truncated RLE literals');
      output.set(bytes.subarray(input, input + retained), written); input += count;
    } else {
      check(input < bytes.length, 'Truncated RLE repeat');
      output.fill(bytes[input++], written, written + retained);
    }
    written += count;
  }
  return output;
}

export function decodeRLEW(bytes) {
  const size = sizeOf(bytes, 2), output = new Uint8Array(size), src = view(bytes), dst = view(output);
  let input = 4, written = 0;
  while (written < size) {
    check(input + 2 <= bytes.length, 'Truncated RLEW word');
    let value = src.getUint16(input, true); input += 2;
    let count = 1;
    if (value === 0xFEFE) {
      check(input + 4 <= bytes.length, 'Truncated RLEW run');
      count = src.getUint16(input, true); value = src.getUint16(input + 2, true); input += 4;
    }
    check(written + count * 2 <= size, 'RLEW output exceeds declared length');
    for (let i = 0; i < count; i++, written += 2) dst.setUint16(written, value, true);
  }
  return output;
}

export function readEGAHeader(bytes) {
  check(bytes.length >= 48, 'Truncated EGA header');
  const data = view(bytes), u16 = offset => data.getUint16(offset, true), u32 = offset => data.getUint32(offset, true);
  // This distribution uses the 64-byte header (six reserved bytes at 28).
  const bitmapTable = u32(8), spriteTable = u32(12);
  const shift = bitmapTable === 64 ? 6 : 0;
  const header = {
    latchPlane: u32(0), spritePlane: u32(4), fontCount: u16(16), fontOffset: u32(18),
    tileCount: u16(28 + shift), tileOffset: u32(30 + shift),
    bitmapCount: u16(34 + shift), bitmapOffset: u32(36 + shift),
    spriteCount: u16(40 + shift), spriteOffset: u32(42 + shift), compression: u16(46 + shift),
    bitmaps: [], sprites: [],
  };
  check(header.latchPlane > 0 && header.spritePlane > 0, 'Invalid graphics plane lengths');
  check(bitmapTable + header.bitmapCount * 16 <= bytes.length, 'Bitmap table exceeds header');
  check(spriteTable + header.spriteCount * 128 <= bytes.length, 'Sprite table exceeds header');
  for (let i = 0; i < header.bitmapCount; i++) {
    const offset = bitmapTable + i * 16;
    header.bitmaps.push({ id: i, name: ascii(bytes.subarray(offset + 8, offset + 16)), width: u16(offset) * 8, height: u16(offset + 2), offset: header.bitmapOffset + u32(offset + 4) });
  }
  for (let i = 0; i < header.spriteCount; i++) {
    const offset = spriteTable + i * 128;
    header.sprites.push({ id: i, name: ascii(bytes.subarray(offset + 16, offset + 28)), width: u16(offset) * 8, height: u16(offset + 2), offset: header.spriteOffset + u16(offset + 6) * 16 + u16(offset + 4), hitbox: [8,10,12,14].map(n => u16(offset + n) / 256) });
  }
  return header;
}

export function decodePlanar(bytes, { width, height, offset = 0, planeSize = width / 8 * height, masked = false }) {
  check(width > 0 && height > 0 && width % 8 === 0 && width * height <= 4 * 1024 * 1024, 'Invalid image dimensions');
  const length = width / 8 * height, planes = masked ? 5 : 4;
  check(offset + length <= planeSize && (planes - 1) * planeSize + offset + length <= bytes.length, 'Image extends beyond graphics planes');
  const rgba = new Uint8ClampedArray(width * height * 4);
  for (let pixel = 0; pixel < width * height; pixel++) {
    const at = offset + (pixel >> 3), mask = 128 >> (pixel & 7);
    let colour = 0;
    for (let plane = 0; plane < 4; plane++) if (bytes[at + plane * planeSize] & mask) colour |= 1 << plane;
    rgba.set(EGA_PALETTE[colour], pixel * 4);
    // EGA AND mask: a set bit preserves the background.
    rgba[pixel * 4 + 3] = masked && (bytes[at + 4 * planeSize] & mask) ? 0 : 255;
  }
  return { width, height, rgba };
}

export function readGraphics(files) {
  const h = readEGAHeader(files.get('EGAHEAD.CK1'));
  const latchFile = files.get('EGALATCH.CK1'), spriteFile = files.get('EGASPRIT.CK1');
  check(latchFile && spriteFile, 'EGAHEAD needs EGALATCH.CK1 and EGASPRIT.CK1');
  const latch = h.compression & 2 ? decodeLZW(latchFile) : latchFile;
  const sprites = h.compression & 1 ? decodeLZW(spriteFile) : spriteFile;
  check(latch.length === h.latchPlane * 4 && sprites.length === h.spritePlane * 5, 'Graphics plane sizes do not match the header');
  const image = (data, spec, planeSize, masked = false) => decodePlanar(data, { ...spec, planeSize, masked });
  return {
    header: h,
    fonts: Array.from({ length: h.fontCount }, (_, id) => ({ id, name: `Glyph ${id}`, ...image(latch, { width: 8, height: 8, offset: h.fontOffset + id * 8 }, h.latchPlane) })),
    tiles: Array.from({ length: h.tileCount }, (_, id) => ({ id, name: `Tile ${id}`, ...image(latch, { width: 16, height: 16, offset: h.tileOffset + id * 32 }, h.latchPlane) })),
    bitmaps: h.bitmaps.map(spec => ({ ...spec, ...image(latch, spec, h.latchPlane) })),
    sprites: h.sprites.map(spec => ({ ...spec, ...image(sprites, spec, h.spritePlane, true) })),
  };
}

export function readLevel(bytes) {
  const expanded = decodeRLEW(bytes), data = view(expanded);
  check(expanded.length >= 32, 'Truncated level header');
  const width = data.getUint16(0, true), height = data.getUint16(2, true), planeSize = data.getUint16(14, true);
  check(width > 0 && height > 0 && width * height <= 1024 * 1024, 'Invalid map dimensions');
  check(data.getUint16(4, true) === 2 && planeSize >= width * height * 2 && planeSize % 16 === 0 && 32 + planeSize * 2 <= expanded.length, 'Invalid map planes');
  const plane = offset => Uint16Array.from({ length: width * height }, (_, i) => data.getUint16(offset + i * 2, true));
  const useful = width * height * 2;
  return {
    width, height, tiles: plane(32), objects: plane(32 + planeSize),
    header: expanded.slice(0, 32),
    tilePadding: expanded.slice(32 + useful, 32 + planeSize),
    objectPadding: expanded.slice(32 + planeSize + useful, 32 + planeSize * 2),
    trailing: expanded.slice(32 + planeSize * 2),
  };
}

export function readSounds(bytes) {
  check(bytes.length >= 32 && ['SND','SPK','SSE'].includes(ascii(bytes.subarray(0,4))), 'Invalid PC speaker archive');
  const data = view(bytes), firstOffset = data.getUint16(16, true);
  // Derive directory length from its first data pointer. In these files the count
  // and reserved fields occur in the opposite order from the wiki description.
  check(firstOffset >= 32 && firstOffset % 16 === 0 && firstOffset <= bytes.length, 'Invalid sound directory');
  const count = firstOffset / 16 - 1;
  return Array.from({ length: count }, (_, id) => {
    const entry = (id + 1) * 16, offset = data.getUint16(entry, true);
    check(offset >= firstOffset && offset < bytes.length, 'Invalid sound offset');
    const divisors = [];
    let at = offset;
    for (; at + 2 <= bytes.length; at += 2) {
      const divisor = data.getUint16(at, true);
      if (divisor === 65535) break;
      divisors.push(divisor);
    }
    check(at + 2 <= bytes.length, 'Sound is missing its terminator');
    const rateByte = bytes[entry + 3];
    return { id: id + 1, name: ascii(bytes.subarray(entry + 4, entry + 16)) || `Sound ${id + 1}`, priority: bytes[entry + 2], rateByte, rate: 140, divisors: Uint16Array.from(divisors) };
  });
}

export function soundSamples(sound, sampleRate = 44100) {
  const samples = new Float32Array(Math.ceil(sound.divisors.length / sound.rate * sampleRate));
  let phase = 0;
  for (let i = 0; i < samples.length; i++) {
    const divisor = sound.divisors[Math.min(sound.divisors.length - 1, Math.floor(i * sound.rate / sampleRate))];
    if (!divisor) { phase = 0; continue; }
    phase = (phase + 1193181 / divisor / sampleRate) % 1;
    samples[i] = phase < 0.5 ? 0.2 : -0.2;
  }
  // Short edge ramps avoid a click when starting or stopping playback.
  const edge = Math.min(128, Math.floor(samples.length / 2));
  for (let i = 0; i < edge; i++) { samples[i] *= i / edge; samples[samples.length - i - 1] *= i / edge; }
  return samples;
}

const CP437_HIGH = 'ÇüéâäàåçêëèïîìÄÅÉæÆôöòûùÿÖÜ¢£¥₧ƒáíóúñÑªº¿⌐¬½¼¡«»░▒▓│┤╡╢╖╕╣║╗╝╜╛┐└┴┬├─┼╞╟╚╔╩╦╠═╬╧╨╤╥╙╘╒╓╫╪┘┌█▄▌▐▀αßΓπΣσµτΦΘΩδ∞φε∩≡±≥≤⌠⌡÷≈°∙·√ⁿ²■ ';
const CP437_LOW = ' ☺☻♥♦♣♠•◘○◙♂♀♪♫☼►◄↕‼¶§▬↨↑↓→←∟↔▲▼';
// Glyph shown by the PC character generator for a code, including the symbols below 32.
export function cp437(code) { return code >= 128 ? CP437_HIGH[code - 128] : code < 32 ? CP437_LOW[code] : code === 127 ? '⌂' : String.fromCharCode(code); }
export function decodeText(bytes) {
  let result = '';
  for (const b of bytes) {
    if (b === 26) break;
    if (b === 13) continue;
    result += b >= 128 ? CP437_HIGH[b - 128] : b === 0 ? '' : String.fromCharCode(b);
  }
  return result;
}

export function readScores(bytes) {
  check(bytes.length === 204, 'Expected a 204-byte score file');
  const data = view(bytes);
  return Array.from({ length: 7 }, (_, id) => ({
    name: ascii(bytes.subarray(112 + id * 13, 125 + id * 13)),
    score: data.getUint32(id * 4, true),
    items: Array.from({ length: 4 }, (_, i) => data.getUint16(28 + id * 8 + i * 2, true)),
    cities: data.getUint16(84 + id * 2, true),
  }));
}

export function readSave(bytes) {
  check(bytes.length === 92, 'Expected a 92-byte save file');
  const data = view(bytes);
  return {
    inventory: Array.from({ length: 9 }, (_, i) => data.getUint16(i * 2, true)),
    completed: Array.from({ length: 16 }, (_, i) => data.getUint16(18 + i * 2, true)),
    lives: data.getInt16(50, true), ammo: data.getUint16(52, true), score: data.getInt32(54, true),
    worldX: data.getInt32(58, true) / 256, worldY: data.getInt32(62, true) / 256,
    viewportX: data.getInt32(66, true) / 256, viewportY: data.getInt32(70, true) / 256,
    cities: Array.from({ length: 9 }, (_, i) => data.getUint16(74 + i * 2, true)),
  };
}

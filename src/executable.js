// Reads data embedded in the game executable. Everything is located at run time
// in the user's own file: the load image is unpacked, then searched by structure
// rather than by release-specific offsets.
import { readMZ, unpackPKLite } from './pklite.js';

const BSAVE_TEXT = [0xFD, 0x00, 0xB8, 0x00, 0x00, 0xA0, 0x0F]; // BASIC BSAVE header: segment B800, 4,000 bytes
export const TILE_BEHAVIOURS = {
  '-2': 'Masked', '-1': 'Foreground', 0: 'None', 1: 'Deadly', 2: 'Door 1', 3: 'Door 2', 4: 'Door 3', 5: 'Door 4',
  6: '500 points', 7: '100 points', 8: '200 points', 9: '1,000 points', 10: '5,000 points',
  11: 'Joystick', 12: 'Battery', 13: 'Vacuum', 14: 'Whiskey', 15: 'Raygun', 16: 'Pogo stick', 17: 'Exit',
  18: 'Keycard 1', 19: 'Keycard 2', 20: 'Keycard 3', 21: 'Keycard 4', 22: 'Message', 23: 'Light switch',
  24: 'Teleporter', 25: 'Switch on', 26: 'Switch off',
};
const TOP_SURFACES = ['Open', 'Solid', 'Slippery', 'Ice', 'Solid (4)'];

export function loadImage(bytes) {
  const mz = readMZ(bytes);
  if (mz.packer === 'PKLite') return unpackPKLite(bytes);
  const signature = String.fromCharCode(...bytes.subarray(0x1C, 0x20));
  if (signature === 'LZ09' || signature === 'LZ91') throw new Error('LZEXE-packed executables are not supported yet');
  return { image: bytes.subarray(mz.headerSize, mz.fileSize), mz, packedStart: null, packedEnd: null };
}

export function findTextScreens(image) {
  const screens = [];
  for (let at = 0; at + BSAVE_TEXT.length + 4000 <= image.length; at++) {
    if (BSAVE_TEXT.every((value, i) => image[at + i] === value)) {
      const offset = at + BSAVE_TEXT.length;
      screens.push({ offset, columns: 80, rows: 25, cells: image.slice(offset, offset + 4000) });
      at = offset + 3999;
    }
  }
  return screens;
}

// Six consecutive arrays of one word per tile: animation, behaviour, then the
// top, right, bottom and left collision flags.
export function findTileInfo(image, tileCount) {
  if (!tileCount) return null;
  const data = new DataView(image.buffer, image.byteOffset, image.byteLength), length = tileCount * 12;
  const word = offset => data.getUint16(offset, true);
  const fits = (offset, still) => {
    // Animated groups occupy consecutive tiles that all carry the group length.
    for (let i = 0; i < tileCount;) {
      const frames = word(offset + i * 2);
      if (frames !== still && frames !== 2 && frames !== 4) return false;
      const run = frames > 1 ? frames : 1;
      for (let k = 1; k < run; k++) if (i + k >= tileCount || word(offset + (i + k) * 2) !== frames) return false;
      i += run;
    }
    let solid = 0;
    for (let i = 0; i < tileCount * 4; i++) {
      const value = word(offset + tileCount * 4 + i * 2);
      if (value > 4) return false;
      if (value) solid++;
    }
    for (let i = 0; i < tileCount; i++) {
      const behaviour = data.getInt16(offset + tileCount * 2 + i * 2, true);
      if (behaviour < -2 || behaviour > 64) return false;
    }
    return solid > 0;
  };
  // Releases mark a static tile with either 1 or 0 frames.
  for (const still of [1, 0]) for (let offset = 0; offset + length <= image.length; offset++) {
    if (!fits(offset, still)) continue;
    const column = index => Array.from({ length: tileCount }, (_, i) => index === 1 ? data.getInt16(offset + (tileCount + i) * 2, true) : word(offset + (index * tileCount + i) * 2));
    const [animation, behaviour, top, right, bottom, left] = [0, 1, 2, 3, 4, 5].map(column);
    return { offset, tiles: Array.from({ length: tileCount }, (_, id) => ({ id, frames: animation[id], behaviour: behaviour[id], top: top[id], right: right[id], bottom: bottom[id], left: left[id] })) };
  }
  return null;
}

export function describeTile(info) {
  if (!info) return null;
  const sides = ['top', 'right', 'bottom', 'left'].filter(side => info[side]);
  return {
    behaviour: TILE_BEHAVIOURS[info.behaviour] ?? `Behaviour ${info.behaviour}`,
    solid: sides.length === 4 ? 'All sides' : sides.length ? sides.join(', ') : 'None',
    surface: TOP_SURFACES[info.top] ?? `Top ${info.top}`,
    frames: info.frames > 1 ? `${info.frames} frames` : 'Static',
  };
}

export function readExecutable(bytes, tileCount = 0) {
  const loaded = loadImage(bytes), text = new TextDecoder('latin1').decode(loaded.image);
  const release = text.match(/\(version ([\d.]+)\s+([\d/]+)\)/);
  return {
    ...loaded,
    release: release ? { version: release[1], date: release[2] } : null,
    screens: findTextScreens(loaded.image),
    tileInfo: findTileInfo(loaded.image, tileCount),
  };
}

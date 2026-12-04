// Player settings for the web shell, kept in localStorage.

const KEY = 'keen1-settings';

// Input bits; they must match game_core::input.
export const BITS = {
  left: 1 << 0,
  right: 1 << 1,
  up: 1 << 2,
  down: 1 << 3,
  jump: 1 << 4,
  fire: 1 << 5,
  status: 1 << 6,
  pogo: 1 << 7,
};

export const ACTIONS = [
  ['left', 'Left'],
  ['right', 'Right'],
  ['up', 'Up'],
  ['down', 'Down'],
  ['jump', 'Jump'],
  ['pogo', 'Pogo stick'],
  ['fire', 'Fire'],
  ['status', 'Status screen'],
];

// The original layout (Ctrl jumps, Alt is the pogo, both fire, Space shows
// the status), plus Z/X/C for keyboards where Ctrl and Alt are awkward.
export const DEFAULT_BINDINGS = {
  left: ['ArrowLeft'],
  right: ['ArrowRight'],
  up: ['ArrowUp'],
  down: ['ArrowDown'],
  jump: ['ControlLeft', 'ControlRight', 'KeyZ'],
  pogo: ['AltLeft', 'AltRight', 'KeyX'],
  fire: ['KeyC'],
  status: ['Space', 'Enter'],
};

export const DEFAULTS = {
  scaling: 'integer',   // 'integer' | 'fit'
  aspect: '4:3',        // '4:3' (the original's tall pixels) | 'square'
  widescreen: 'off',    // 'off' | '16:10' | '16:9' | 'fill'
  wideWake: true,      // creatures wake in the widescreen sides too
  smooth: false,
  sound: true,
  volume: 0.6,
  touch: 'auto',        // 'auto' | 'on' | 'off'
  pauseOnBlur: true,
  bindings: DEFAULT_BINDINGS,
};

export function loadSettings() {
  try {
    const stored = JSON.parse(localStorage.getItem(KEY) || '{}');
    const bindings = { ...DEFAULT_BINDINGS };
    for (const [action] of ACTIONS) {
      if (Array.isArray(stored.bindings?.[action])) bindings[action] = stored.bindings[action].filter((c) => typeof c === 'string');
    }
    return { ...DEFAULTS, ...stored, bindings };
  } catch {
    return { ...DEFAULTS, bindings: { ...DEFAULT_BINDINGS } };
  }
}

export function saveSettings(settings) {
  try {
    localStorage.setItem(KEY, JSON.stringify(settings));
  } catch { /* private mode: settings last for this visit */ }
}

/** A readable name for a KeyboardEvent.code. */
export function keyLabel(code) {
  const named = {
    ControlLeft: 'Left Ctrl', ControlRight: 'Right Ctrl', AltLeft: 'Left Alt', AltRight: 'Right Alt',
    ShiftLeft: 'Left Shift', ShiftRight: 'Right Shift', MetaLeft: 'Left ⌘', MetaRight: 'Right ⌘',
    ArrowLeft: '←', ArrowRight: '→', ArrowUp: '↑', ArrowDown: '↓', Space: 'Space', Enter: 'Enter',
  };
  if (named[code]) return named[code];
  if (/^Key[A-Z]$/.test(code)) return code.slice(3);
  if (/^Digit\d$/.test(code)) return code.slice(5);
  if (/^Numpad/.test(code)) return `Num ${code.slice(6)}`;
  return code;
}

/** Map each bound key code to its input bits. */
export function bindingBits(bindings) {
  const map = new Map();
  for (const [action, codes] of Object.entries(bindings)) {
    for (const code of codes) map.set(code, (map.get(code) || 0) | BITS[action]);
  }
  return map;
}

/**
 * How many columns to add on each side of the 320-pixel picture so it
 * matches `ratio` (width / height) at the chosen pixel aspect.
 */
export function extraColumns(ratio, aspect, maxExtra) {
  if (!ratio) return 0;
  const width = ratio * 200 * pixelHeight(aspect);
  return Math.max(0, Math.min(maxExtra, Math.round((width - 320) / 2)));
}

/** Displayed height of one game pixel relative to its width. */
export const pixelHeight = (aspect) => (aspect === 'square' ? 1 : 1.2);

/**
 * Scale factors (CSS pixels per game pixel, across and down) for a picture
 * of `vw` x `vh` game pixels in a box of `availW` x `availH` CSS pixels:
 * whole numbers ('integer') or the largest fit ('fit'). Tall 4:3 pixels are
 * 1.2 times as high as wide; with whole numbers the rows round to the
 * nearest whole number (exact at 5x, 10x...).
 */
export function displayScale(vw, vh, availW, availH, scaling, aspect) {
  const ph = pixelHeight(aspect);
  if (scaling === 'integer') {
    const s = Math.max(1, Math.floor(Math.min(availW / vw, availH / (vh * ph))));
    return { sx: s, sy: ph === 1 ? s : Math.max(1, Math.round(s * ph)) };
  }
  const s = Math.max(0.25, Math.min(availW / vw, availH / (vh * ph)));
  return { sx: s, sy: s * ph };
}

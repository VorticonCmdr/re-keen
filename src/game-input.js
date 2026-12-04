// Input for the web shell: rebindable keys, gamepads and touch controls.
// Everything ends up as the core's input bitfield plus typed keys.

import { BITS, bindingBits } from './game-settings.js';

// Standard gamepad layout (https://w3c.github.io/gamepad/#remapping).
const PAD = { A: 0, B: 1, X: 2, Y: 3, BACK: 8, START: 9, UP: 12, DOWN: 13, LEFT: 14, RIGHT: 15 };
const STICK_DEAD_ZONE = 0.45;

export const GAMEPAD_HELP = [
  ['D-pad or left stick', 'move'],
  ['A', 'jump'],
  ['B', 'pogo stick'],
  ['X', 'fire'],
  ['Y', 'status screen'],
  ['Start', 'menu (Esc)'],
  ['Back', 'help (F1)'],
];

export class Input {
  /**
   * @param {object} game  the WebGame (for typed keys)
   * @param {object} bindings  action -> KeyboardEvent.code list
   */
  constructor(game, bindings) {
    this.game = game;
    this.keyBits = 0;
    this.touchBits = 0;
    this.padBits = 0;
    this.padButtons = [];
    this.padName = '';
    this.enabled = false;
    this.capture = null; // set while the settings wait for a new binding
    this.setBindings(bindings);
  }

  setBindings(bindings) {
    this.codes = bindingBits(bindings);
    this.keyBits = 0;
  }

  /** The bitfield for this tick. */
  bits() {
    this.pollGamepad();
    return this.keyBits | this.touchBits | this.padBits;
  }

  clear() {
    this.keyBits = 0;
    this.touchBits = 0;
  }

  /** Handle a keyboard event; returns true if it was used. */
  key(e, down) {
    if (this.capture) {
      if (down) {
        e.preventDefault();
        this.capture(e.code);
      }
      return true;
    }
    if (!this.enabled) return false;
    const bit = this.codes.get(e.code);
    if (bit !== undefined) this.keyBits = down ? this.keyBits | bit : this.keyBits & ~bit;
    // Typed keys feed menus, prompts, name entry, hotkeys and cheats.
    const used = this.game.key_event(e.key, down);
    if (bit !== undefined || used || e.key === 'Alt') e.preventDefault();
    return bit !== undefined || used;
  }

  /** Send a typed key press (down and up), e.g. from a gamepad or touch button. */
  type(name) {
    this.game.key_event(name, true);
    this.game.key_event(name, false);
  }

  pollGamepad() {
    const pads = navigator.getGamepads ? [...navigator.getGamepads()].filter(Boolean) : [];
    const pad = pads.find((p) => p.connected);
    if (!pad) {
      this.padBits = 0;
      this.padName = '';
      return;
    }
    this.padName = pad.id;
    const pressed = (i) => !!pad.buttons[i]?.pressed;
    const [ax = 0, ay = 0] = pad.axes;
    let bits = 0;
    if (pressed(PAD.LEFT) || ax < -STICK_DEAD_ZONE) bits |= BITS.left;
    if (pressed(PAD.RIGHT) || ax > STICK_DEAD_ZONE) bits |= BITS.right;
    if (pressed(PAD.UP) || ay < -STICK_DEAD_ZONE) bits |= BITS.up;
    if (pressed(PAD.DOWN) || ay > STICK_DEAD_ZONE) bits |= BITS.down;
    if (pressed(PAD.A)) bits |= BITS.jump;
    if (pressed(PAD.B)) bits |= BITS.pogo;
    if (pressed(PAD.X)) bits |= BITS.fire;
    if (pressed(PAD.Y)) bits |= BITS.status;
    // Start and Back stand in for keys the game reads as typed keys.
    const was = this.padButtons;
    if (this.enabled) {
      if (pressed(PAD.START) && !was[PAD.START]) this.type('Escape');
      if (pressed(PAD.BACK) && !was[PAD.BACK]) this.type('F1');
    }
    this.padButtons = pad.buttons.map((b) => b.pressed);
    this.padBits = this.enabled ? bits : 0;
  }
}

/**
 * Wire the on-screen controls in `root`: a direction pad (`[data-pad]`),
 * buttons that hold input bits (`[data-bit]`) and buttons that type a key
 * (`[data-key]`). A `[data-keyboard]` button opens the device keyboard
 * through `textInput`, for name entry and prompts.
 */
export function setupTouch(root, input, textInput) {
  const held = new Map(); // pointerId -> bits

  const update = () => {
    let bits = 0;
    for (const b of held.values()) bits |= b;
    input.touchBits = bits;
  };

  const pad = root.querySelector('[data-pad]');
  const padBits = (e) => {
    const r = pad.getBoundingClientRect();
    const dx = (e.clientX - (r.left + r.width / 2)) / (r.width / 2);
    const dy = (e.clientY - (r.top + r.height / 2)) / (r.height / 2);
    if (Math.hypot(dx, dy) < 0.25) return 0;
    // Eight directions: a diagonal when the angle is near one.
    const angle = Math.atan2(dy, dx);
    const sector = Math.round(angle / (Math.PI / 4)); // -4..4, 0 = right
    const dirs = {
      0: BITS.right, 1: BITS.right | BITS.down, 2: BITS.down, 3: BITS.down | BITS.left,
      4: BITS.left, '-4': BITS.left, '-3': BITS.left | BITS.up, '-2': BITS.up, '-1': BITS.up | BITS.right,
    };
    return dirs[sector] || 0;
  };
  const showPad = () => {
    const bits = [...held.entries()].filter(([id]) => padPointers.has(id)).reduce((a, [, b]) => a | b, 0);
    for (const [dir, bit] of Object.entries({ up: BITS.up, down: BITS.down, left: BITS.left, right: BITS.right })) {
      pad.querySelector(`[data-dir="${dir}"]`)?.classList.toggle('on', !!(bits & bit));
    }
  };
  const padPointers = new Set();
  pad.addEventListener('pointerdown', (e) => {
    e.preventDefault();
    pad.setPointerCapture(e.pointerId);
    padPointers.add(e.pointerId);
    held.set(e.pointerId, padBits(e));
    update();
    showPad();
  });
  pad.addEventListener('pointermove', (e) => {
    if (!padPointers.has(e.pointerId)) return;
    held.set(e.pointerId, padBits(e));
    update();
    showPad();
  });
  const padUp = (e) => {
    padPointers.delete(e.pointerId);
    held.delete(e.pointerId);
    update();
    showPad();
  };
  pad.addEventListener('pointerup', padUp);
  pad.addEventListener('pointercancel', padUp);

  for (const button of root.querySelectorAll('[data-bit]')) {
    const bit = button.dataset.bit.split('|').reduce((a, name) => a | BITS[name], 0);
    const down = (e) => {
      e.preventDefault();
      button.setPointerCapture(e.pointerId);
      held.set(e.pointerId, bit);
      button.classList.add('on');
      update();
    };
    const up = (e) => {
      held.delete(e.pointerId);
      button.classList.remove('on');
      update();
    };
    button.addEventListener('pointerdown', down);
    button.addEventListener('pointerup', up);
    button.addEventListener('pointercancel', up);
  }

  for (const button of root.querySelectorAll('[data-key]')) {
    button.addEventListener('pointerdown', (e) => {
      e.preventDefault();
      input.type(button.dataset.key);
    });
  }

  // The device keyboard: characters arrive as `input` events.
  root.querySelector('[data-keyboard]')?.addEventListener('pointerdown', (e) => {
    e.preventDefault();
    textInput.focus();
  });
  textInput.addEventListener('input', () => {
    for (const ch of textInput.value) input.type(ch);
    textInput.value = '';
  });
  textInput.addEventListener('keydown', (e) => {
    if (['Enter', 'Backspace', 'Escape'].includes(e.key)) {
      e.preventDefault();
      e.stopPropagation();
      input.type(e.key);
    }
  });

  root.addEventListener('contextmenu', (e) => e.preventDefault());
}

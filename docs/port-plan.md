# Plan to finish the Keen 1 port

Status of the Rust/wasm game (`game.html`, `game-core`, `game-web`,
`game-desktop`) and the work left to make it play and look like the original.

The remaining work is mostly replacing approximations with facts from
`KEEN1.EXE`. So far behaviour has been grounded in the level data and KeenWiki;
the rest needs the binary itself. Phase 0 confirmed or corrected the earlier guesses; what remains is backed by
the notes.

## Done so far

- Decoders (LZW, RLE, RLEW, PKLite, planar EGA, levels, tile info, sounds, font).
- World map plus all 16 levels, camera, tile animation.
- Keen physics, pogo, raygun and ammo, pickups, score, ship parts, lives.
- Keycard doors (door behaviours 2-5 pair with key behaviours 18-21).
- Per-creature AI with verified object codes: 1 Yorp, 2 Garg, 3 Vorticon,
  4 Butler Robot, 5 Tank Robot. Corpses and death animations.
- Keen's death leap, map sprites, pogo and firing poses.
- Title, main menu, difficulty select, Story and Help screens.
- Save/load in the 92-byte `SAVEDx.CKy` format.
- PC-speaker sound effects from `SOUNDS.CK1`.

## Phase 0: One-time RE foundation — done

The executable was unpacked, rebuilt as an MZ file and decompiled in Ghidra; the
findings are in [keen1-re-notes.md](keen1-re-notes.md). The phases below were
corrected against them. The biggest surprises: the game runs at about 24 fps
with movement scaled by timer tics, the difficulty select does not exist, and
switches, bridges and dark levels are Keen 2/3 code that no Keen 1 level uses.

## Phase 1: Core game-flow corrections — done

- **Timing**: switch the simulation to the original frame model: one frame per
  6 PIT tics (145.65 Hz timer, about 24.3 fps), velocities in 1/256 px per tic,
  including the integrator quirk. The shells keep presenting at their own rate.
- **Death** returns Keen to the world map at the spot he entered from, minus a
  life, after the original death sequence (freeze, then fly up off the screen).
  Dying also takes back the ship part collected in that level and clears keys.
- **Winning**: the finale starts on leaving the level that completes the four
  parts; finishing all 16 levels by itself does nothing. The ship on the map
  only shows the missing-parts window.
- **Difficulty select** does not exist in the original: remove it.
- **Lives and score**: start with 4 lives, 0 ammo, score 0; the game goes on
  while lives >= 0; an extra life every 20000 points; ship parts +10000.
- **Status screen** on Space (exact layout in the notes) replaces the HTML
  status line as the in-game display.
- **Save format**: fix the ship-part order to match the executable.

## Phase 2: Exact physics and controls — done

Walking and a full jump match the original frame by frame (measured in
DOSBox from Keen's object in memory; both are regression tests in `world.rs`).
The original layout is the default; Z/X/C are alternatives.


- Keen's physics from the notes: walk acceleration 2 per tic up to 120,
  friction 3, air control, gravity 3 per tic clamped to [-400, 200], the 6-frame
  jump wind-up with jump power growing while the button is held, pogo bounce and
  its held-button boost, Keen's hitbox from the sprite table, and the
  vertical-then-horizontal tile clipping that makes one-way platforms work.
- Floor types: slippery (top value 2) and ice (top value 3, fixed slide speed).
- Controls: Ctrl = jump, Alt = pogo, both together = fire, as in the original,
  offered as an option next to the current layout.
- Shots: speed 400 per tic, no lifetime (removed 8 tiles off screen), the splash
  on walls, shots cancelling each other.
- Exact player animation: wind-up frames, pogo frames, shooting pose of at least
  36 tics, death sequence.

## Phase 3: Exact creatures and objects — done

- Each creature's state machine, speeds, timers and random choices from the
  notes, using the original's two random generators: Yorp (stomp stun, push),
  Garg (look, then charge only on Keen's floor), Vorticon (random speed and
  jumps, 4 shots), Butler and Tank (only ones that turn at ledges, push Keen,
  Tank fires on a timer), corpses advancing every 40 tics.
- Ice cannons (codes 6-9): fire every 128 tics in a fixed direction, ice
  freezes Keen (KEENSICLE, KEENMELT), chunks on impact.
- Level 16: the Vorticon Commander (105 hit points) and the chain (code 10)
  whose shooting drops a block of tiles onto him.
- Sleep/wake windows and off-screen culling as in the original.

## Phase 4: Remaining tile behaviours and map features — done

The map, level 1's start and the ship window are pixel-identical to the
original in DOSBox. Statue and ship text is read from KEEN1.EXE at run time,
so no game text is stored in the repository. The EGA border is cyan, flashing
yellow after a Vorticon dies, in both shells.

Original scope:


- Tile animation by the original per-group lookup (every 16 tics); pickups and
  opened doors leave tile 0x8f.
- Doors open exactly two cells, use up the key, slide down over 160 tics.
- Exit: only from walking, then the walk-through-the-door sequence.
- Yorp-statue messages in their windows (text from the EXE), levels 2, 6, 9,
  10, 11, 12 and 15.
- Level 13's teleporter back to the map.
- Map: movement 4 px per frame, entering with a button (not Up), position kept
  across levels, dead-zone camera, done markers, level gates (levels 1 and 7),
  the three map teleporters with their animation, the ship window.
- Not needed: switches, bridges, the light switch and dark levels are dead code
  in Keen 1.

## Phase 5: Presentation — done

Every screen was compared with the original in DOSBox: the title, menu,
story, help, previews, high scores, prompts, cheats, game over with name
entry and the whole finale are pixel-identical apart from animation phase.
SCORES.CK1 comes out byte-identical. The shells keep written files in local
storage (web) or `GAME_DIR/saves` (desktop). Every sound the original plays
is triggered; the seven unused ones are never played by the original either.

Original scope:


- Startup: the intro (logo rising over the starfield) on LEVEL90, then the
  attract loop of title, credits and high scores with palette fades.
- Main menu window with the original seven items and the spinning cursor;
  "Continue Game" loads saves 1-9, the demo entry restarts the attract loop.
- Text viewer for STORYTXT, HELPTEXT (F1) and ENDTEXT with the original
  reflow, frame and scrolling.
- High scores from and to SCORES.CK1 (in the browser, local storage), with
  name entry.
- The finale: map scene, LEVEL81 flight, FINALE.CK1 picture with the scripted
  windows, ENDTEXT.
- In-game hotkeys (Esc quit window, F2 sound, F5 save on the map), cheats, all
  remaining sound triggers, window drawing with the font's frame glyphs.

## Phase 6: Verification and wrap-up — done

- Compared against the original in DOSBox, level by level: input fed to the
  original's demo player and replayed on the port. All 16 levels match object
  for object and frame for frame up to their end (after nine fixes the
  recordings exposed; see the RE notes, "Replaying recorded input"). The exit
  door's over-Keen tiles were checked frame by frame as well.
- Played through all 16 levels to the ending: `game-core/examples/playthrough.rs`
  drives `Game` through the calls both shells make, from the title through every
  level, the finale and the ending text to a ranked score written to
  `SCORES.CK1`. The web and desktop shells only translate input and present
  frames and sound.
- Documented the port in `docs/game-port.md`. The game commits touch only game
  files and these docs, so they separate cleanly from the viewer/editor work.

## Verification setup

DOSBox for comparisons runs as a separate headless instance (its own port and
config directory, a scratch copy of the game files), so it does not disturb
any other DOSBox session on the machine.

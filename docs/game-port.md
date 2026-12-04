# The Keen 1 port

A reimplementation of Commander Keen 1 in Rust that plays like the DOS original
(`KEEN1.EXE` 1.34): the same physics in the same units and timing, the same
creatures, screens, prompts, sounds, saves and score table. It needs the original
game files, which are read at run time and never copied into the repository; all
game text is read from `KEEN1.EXE` and the text files.

- `game-core`: the game, with no I/O. Decoders, the simulation (`world.rs`, which
  mirrors the original's object table and frame loop), the front end (`front.rs`),
  the finale (`finale.rs`), screens and sound.
- `game-web`: the wasm-bindgen wrapper; `game.html` and `src/game.js` are the page.
- `game-desktop`: a native window (minifb).

Reverse-engineering notes are in [keen1-re-notes.md](keen1-re-notes.md), the work
plan in [port-plan.md](port-plan.md).

## Running

Put the original files in `game/`.

- Web: `npm run wasm`, then `npm run dev` and open `/game.html`. Files the game
  writes (`SCORES.CK1`, `SAVEDn.CK1`) are kept in the browser's local storage.
- Desktop: `cargo run --release -p game-desktop [GAME_DIR]`. Written files go to
  `GAME_DIR/saves` (or `KEEN_SAVE_DIR`); the originals are never overwritten.

Controls are the original's: arrows move, Ctrl jumps, Alt uses the pogo stick,
Ctrl+Alt fires, Space shows the status screen (Enter as well), F1 help, F2 sound,
F5 save (on the map), Esc quits. On the web page Z, X and C stand in for Ctrl,
Alt and fire. The original's cheats work too (G+O+D, C+T+Space).

## Checks

- `cargo test -p game-core`: unit tests, plus checks against the original files
  when `game/` is present (they skip without it).
- `cargo run --release -p game-core --example playthrough`: plays the whole game
  from the title to the ending and the score table through the same API the
  shells use, with the original's cheats and a planner that tries inputs on a
  copy of the simulation. It takes a few minutes and fails if any level cannot
  be finished.
- `KEEN_HEADLESS=1 cargo run -p game-desktop`: a quick start-up check of the
  desktop build.

## How it was verified

Everything was compared with the original running in DOSBox: screens and fades
frame by frame, the score table byte for byte, and gameplay by feeding the
original's own demo player exact input and replaying the same input on the port.
Recordings of all 16 levels (walking, jumping, pogo, firing, every creature and
the random number generator) match the original object for object and frame for
frame. The method is described in the RE notes under "Replaying recorded input".

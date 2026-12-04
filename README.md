# Commander Keen 1 — browser port

The first step toward an HTML / vanilla JavaScript port: an asset viewer and level editor that read the original DOS files directly. Vite provides local development and produces a static build suitable for GitHub Pages.

## Run locally

Requires Node.js 22.12+ (or a newer supported Node version).

```sh
npm install
npm run dev
```

Open the address printed by Vite, then `/viewer.html` or `/level.html`. The development server automatically reads files from the local `game/` directory. You can also choose a folder, choose individual files, or drag files onto the page. Individual selections merge, allowing missing companion files to be added later. Nothing is uploaded.

```sh
npm test
npm run build
npm run preview
```

Production preview uses the file picker; automatic `game/` loading exists only in development.

## Viewer

- Tiles, colour font glyphs, named bitmaps, and masked sprite frames.
- Sprite animation groups and collision rectangles; image zoom and PNG export.
- Ending and preview screens, including their original EGA plane padding.
- Full level maps, scrolling, zoom, object-ID overlays, and tile/object inspection.
- All PC-speaker sound slots, including unnamed placeholder entries; playback, volume, stop, waveform previews, and WAV export. Playback synthesizes square waves at the game's 140 Hz effect-update rate rather than playing prerecorded audio.
- DOS text files, high scores, and save-file inspection when saves are supplied.
- The exit screen and the tile properties (behaviour, collision, animation), read from `KEEN1.EXE`. The executable is PKLite-unpacked in the browser and searched by structure each time it is loaded; nothing is pre-extracted.
- A sheet of all 256 font glyphs, alongside the individual glyphs.
- Every imported file is also listed under Files, with a binary preview and original-file download. The executable can also be downloaded as its unpacked image.
- Search across names, numbers, files, and tile behaviours (`/` focuses the search). The detail view has previous/next (arrow keys), zoom, PNG copy and download, and a shareable link per asset.

Verified against the supplied Keen 1 distribution: 611 tiles, 119 sprite frames, 256 font glyphs, 21 pictures (18 bitmaps plus 3 full screens), 19 maps, and 63 sound slots. The viewer currently targets `.CK1`; episode 2/3 support and gameplay come later.

This copy's `KEEN1.EXE` (game version 1.34) holds one exit screen and no monochrome font: the game draws all text with the `EGALATCH.CK1` glyphs. See [docs/local-format-observations.md](docs/local-format-observations.md). The exit screen's letters are drawn with a system monospace font, because the PC's own character ROM is not part of the game files. Only PKLite "large" packing is unpacked; LZEXE-packed releases are not supported yet. Maps show the tile plane plus object IDs, not a simulation of entities or gameplay. Exported sounds approximate PC-speaker output; browser audio is not cycle-accurate DOS hardware emulation.

## Level editor

Open `/level.html`, or follow **Level editor** from the asset viewer. Local development loads the game files automatically; the static build supports choosing files, a folder, or drag and drop. For a visual palette, supply `EGAHEAD.CK1`, `EGALATCH.CK1`, and `EGASPRIT.CK1` alongside the levels.

- Paint scenery and objects separately with brush sizes, eraser, flood fill, filled/outline rectangles, and an eyedropper.
- Search the tile palette; use favorites, recently used tiles, the “In level” filter, and filters by tile property (solid, deadly, items, doors and exits, foreground, animated).
- With `KEEN1.EXE` supplied, the **Collision** overlay (C) outlines solid faces and tints hazards and special tiles; the inspector and palette name each tile's behaviour.
- Switch between open levels with the tabs in the header; a dot marks unsaved changes.
- Select regions to copy, cut, paste, clear, or flip. Copy and paste include both layers; clearing affects the active layer.
- Pan with Space + drag or the middle mouse button; zoom smoothly with Ctrl/⌘ + wheel or a pinch, or use the controls. Use the minimap or Go to for navigation.
- Create and resize levels, with anchored content and undo for cropped areas. Each open level retains its own undo/redo history during the session.
- Inspect or enter exact tile/object IDs. Unknown object numbers are preserved, and world-map entrances have their own palette.
- Browser-local drafts recover levels, graphics, favorites, and recent tiles after reopening. Undo history starts fresh on reopening. Use one editor tab per workspace to avoid conflicting draft saves.
- **Download .CK1** writes the original two-plane RLEW format. Download exports a separate file; it never writes into `game/`. The level check reports missing/duplicate start points and tiles outside the loaded palette.

The **?** button lists keyboard shortcuts. On the canvas, arrow keys move the cursor and Enter paints; Tab changes layer. Ctrl/⌘ Z undoes, Ctrl/⌘ Shift Z redoes, and Ctrl/⌘ S downloads. For smaller windows, **Inspector** opens the navigation and inspection panel.

Export preserves unknown header words, plane padding, and trailing bytes when dimensions remain unchanged; resizing creates new padding and drops the old trailing bytes. All 19 supplied levels round-trip with byte-identical decompressed data. Compression may differ. File validity is checked here; gameplay and DOS execution are not simulated. New file numbers still need appropriate world-map/executable integration to become playable in the original game.

Object labels follow [KeenWiki's sprite spawning reference](https://keenwiki.shikadi.net/wiki/Patch:Sprite_spawning); world-map entrances follow the [Keen 1 world-map reference](https://keenwiki.shikadi.net/wiki/Patch:Map_(Keen_1)). Sprite previews are representative frames, not live entities.

## Playable game

`game.html` runs a Rust/WebAssembly port of the game itself (`game-core`, `game-web`, and a native build in `game-desktop`), verified frame by frame against the original in DOSBox. Build it with `npm run wasm`, then open `/game.html` on the dev server. See [docs/game-port.md](docs/game-port.md).

## Original files and Git

`game/` is entirely ignored by Git. Original files and generated exports are not included in the application bundle. `node_modules/`, `dist/`, and operating-system metadata are also ignored. The source and format documentation can be shared independently of the game data.

## GitHub Pages later

`npm run build` creates `dist/` with `index.html`, `viewer.html`, and `level.html`. Vite's relative base (`./`) allows this build to work below a repository path. Publish only `dist/` when deployment is requested. Visitors will supply their own files through the browser picker; no original files need to be hosted. See [Vite's deployment documentation](https://vite.dev/guide/static-deploy.html#github-pages).

## Structure

- `src/formats.js`: reusable, browser-independent decompression and binary decoding.
- `src/pklite.js` and `src/executable.js`: PKLite unpacking, and location of the text screens and tile properties inside the executable.
- `src/catalog.js`: assembles assets and reports per-file decoding failures.
- `src/ui.css` and `src/icons.js`: design tokens, controls, and icons shared by both pages.
- `src/viewer.js` and `src/viewer.css`: canvas rendering, audio synthesis controls, and viewer UI.
- `src/level-editor.js` and `src/level-editor.css`: level editing, navigation, palette, and local draft storage.
- `src/level-model.js`: editing transactions, selection copies, resizing, undo/redo, and original-format encoding.
- `tests/level-model.test.js`: edit-history, clipping, compression, persistence, and original-level round-trip checks.
- `vite.config.js`: development-only local-file endpoint and static build configuration.
- `tests/formats.test.js` and `tests/executable.test.js`: synthetic decoder cases and optional checks against local original files.
- `docs/`: format references and observations from the supplied files.

The synthetic tests run without game data. The original-file integration test skips automatically when the local archive is absent.

## Sources

Format research comes from [ModdingWiki's Keen 1–3 reference](https://moddingwiki.shikadi.net/wiki/Commander_Keen_1-3) and its linked format pages, credited in `docs/`. Details that differ in the supplied files are recorded in [local format observations](docs/local-format-observations.md).

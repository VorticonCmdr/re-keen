# Commander Keen 1 — browser port

The first step toward an HTML / vanilla JavaScript port: an asset viewer that reads the original DOS files directly. Vite provides local development and produces a static build suitable for GitHub Pages.

## Run locally

Requires Node.js 22.12+ (or a newer supported Node version).

```sh
npm install
npm run dev
```

Open the address printed by Vite, then `/viewer.html`. The development server automatically reads files from the local `game/` directory. You can also choose a folder, choose individual files, or drag files onto the page. Individual selections merge, allowing missing companion files to be added later. Nothing is uploaded.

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
- Every imported file is also listed under Files, with a binary preview and original-file download.

Verified against the supplied Keen 1 distribution: 611 tiles, 119 sprite frames, 256 font glyphs, 21 pictures (18 bitmaps plus 3 full screens), 19 maps, and 63 sound slots. The viewer currently targets `.CK1`; episode 2/3 support and gameplay come later.

The PKLite-packed `KEEN1.EXE` is listed as a binary, but its embedded tile-behavior arrays, monochrome font, and exit screens are not yet extracted. Maps show the tile plane plus object IDs, not a simulation of entities or gameplay. Exported sounds approximate PC-speaker output; browser audio is not cycle-accurate DOS hardware emulation.

## Original files and Git

`game/` is entirely ignored by Git. Original files and generated exports are not included in the application bundle. `node_modules/`, `dist/`, and operating-system metadata are also ignored. The source and format documentation can be shared independently of the game data.

## GitHub Pages later

`npm run build` creates `dist/` with both `index.html` and `viewer.html`. Vite's relative base (`./`) allows this build to work below a repository path. Publish only `dist/` when deployment is requested. Visitors will supply their own files through the browser picker; no original files need to be hosted. See [Vite's deployment documentation](https://vite.dev/guide/static-deploy.html#github-pages).

## Structure

- `src/formats.js`: reusable, browser-independent decompression and binary decoding.
- `src/catalog.js`: assembles assets and reports per-file decoding failures.
- `src/viewer.js` and `src/viewer.css`: canvas rendering, audio synthesis controls, and viewer UI.
- `vite.config.js`: development-only local-file endpoint and static build configuration.
- `tests/formats.test.js`: synthetic decoder cases and optional checks against local original files.
- `docs/`: format references and observations from the supplied files.

The synthetic tests run without game data. The original-file integration test skips automatically when the local archive is absent.

## Sources

Format research comes from [ModdingWiki's Keen 1–3 reference](https://moddingwiki.shikadi.net/wiki/Commander_Keen_1-3) and its linked format pages, credited in `docs/`. Details that differ in the supplied files are recorded in [local format observations](docs/local-format-observations.md).

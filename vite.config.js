import { defineConfig } from 'vite';
import { readdir, readFile } from 'node:fs/promises';
import { resolve } from 'node:path';

// Development-only endpoint. Original files never enter the production bundle.
function localGameFiles() {
  const directory = resolve('game');
  return {
    name: 'local-game-files',
    configureServer(server) {
      server.middlewares.use('/__local_game', async (req, res) => {
        try {
          const names = (await readdir(directory, { withFileTypes: true }))
            .filter(entry => entry.isFile() && !entry.name.startsWith('.'))
            .map(entry => entry.name).sort();
          const name = decodeURIComponent((req.url || '/').split('?')[0].slice(1));
          res.setHeader('Cache-Control', 'no-store');
          if (!name) {
            res.setHeader('Content-Type', 'application/json');
            res.end(JSON.stringify(names));
          } else if (names.includes(name)) {
            res.setHeader('Content-Type', 'application/octet-stream');
            res.end(await readFile(resolve(directory, name)));
          } else {
            res.statusCode = 404;
            res.end('File not found');
          }
        } catch {
          res.statusCode = 404;
          res.end('Local game directory is unavailable. Choose game files in the viewer.');
        }
      });
    },
  };
}

export default defineConfig({
  base: './',
  publicDir: false,
  plugins: [localGameFiles()],
  // Cargo's target/ holds tens of thousands of files that change on every
  // build; watching it keeps the dev server busy and slows every request.
  server: { watch: { ignored: ['**/target/**', '**/dist/**'] } },
  build: {
    rollupOptions: {
      input: { index: resolve('index.html'), viewer: resolve('viewer.html'), level: resolve('level.html'), game: resolve('game.html') },
    },
  },
});

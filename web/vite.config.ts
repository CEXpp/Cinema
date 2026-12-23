import { readFileSync } from 'node:fs';
import { defineConfig } from 'vite';
import vue from '@vitejs/plugin-vue';

// Use the upstream, self-hosted worker. No Blob workers or external CDN.
const resources = {
  'assets/dolby.worker.js': 'dist/bundles/mediabunny-ac3.worker.js',
  'licenses/mediabunny.txt': 'LICENSE',
  'licenses/ffmpeg.txt': 'licenses/ffmpeg/COPYING.LGPLv2.1',
  'licenses/ffmpeg-build.txt': 'README.md',
};
const read = (path: string) => readFileSync('node_modules/@mediabunny/ac3/' + path);
export default defineConfig({
  plugins: [
    vue(),
    {
      name: 'audio-worker',
      generateBundle() {
        for (const [fileName, path] of Object.entries(resources)) {
          this.emitFile({ type: 'asset', fileName, source: read(path) });
        }
      },
      configureServer(server) {
        for (const [file, path] of Object.entries(resources)) {
          server.middlewares.use('/' + file, (_req, res) => {
            res.setHeader('Content-Type', file.endsWith('.js') ? 'text/javascript' : 'text/plain');
            res.end(read(path));
          });
        }
      },
    },
  ],
});

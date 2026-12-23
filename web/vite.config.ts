import { readFileSync } from 'node:fs';
import { defineConfig } from 'vite';
import vue from '@vitejs/plugin-vue';

// Use the upstream, self-hosted worker. No Blob workers or external CDN.
const resources: Record<string, string> = {
  'assets/prores.worker.js': 'turbores/dist/turbores.worker.js',
  'licenses/turbores.txt': 'turbores/LICENSE',
  'assets/hevc/decode-worker.js': '@hevcjs/mediabunny-plugin/dist/decode-worker.js',
  'assets/hevc/hevc-decode.js': '@hevcjs/core/dist/wasm/hevc-decode.js',
  'assets/hevc/hevc-decode.wasm': '@hevcjs/core/dist/wasm/hevc-decode.wasm',
  'licenses/hevc.txt': '@hevcjs/core/LICENSE',
  'licenses/hevc-plugin.txt': '@hevcjs/mediabunny-plugin/LICENSE',
  'licenses/mediabunny.txt': '@mediabunny/ac3/LICENSE',
  'licenses/ffmpeg.txt': '@mediabunny/ac3/licenses/ffmpeg/COPYING.LGPLv2.1',
};
for (const [asset, pkg] of Object.entries({
  dolby: 'ac3',
  dts: 'dts',
  truehd: 'truehd',
  aac: 'aac-encoder',
})) {
  resources['assets/' + asset + '.worker.js'] =
    '@mediabunny/' + pkg + '/dist/bundles/mediabunny-' + pkg + '.worker.js';
  resources['licenses/ffmpeg-build' + (pkg === 'ac3' ? '' : '-' + pkg) + '.txt'] =
    '@mediabunny/' + pkg + '/README.md';
}
const read = (path: string) => readFileSync('node_modules/' + path);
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
            res.setHeader(
              'Content-Type',
              file.endsWith('.js')
                ? 'text/javascript'
                : file.endsWith('.wasm')
                  ? 'application/wasm'
                  : 'text/plain',
            );
            res.end(read(path));
          });
        }
      },
    },
  ],
});

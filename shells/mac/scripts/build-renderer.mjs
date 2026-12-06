// Bundle the macOS desktop renderer (app, render worker, styles) into dist/renderer-mac.
import path from 'node:path';
import { buildRenderer } from '../../../packages/core/scripts/build-renderer.mjs';

const macDir = path.resolve(import.meta.dirname, '..');
const root = path.resolve(macDir, '..', '..');
await buildRenderer({
  entry: path.join(macDir, 'renderer/app-mac.js'),
  css: path.join(root, 'packages/core/src/ui/styles/app.css'),
  outDir: path.join(root, 'dist', 'renderer-mac'),
  target: 'safari16.4',
  html: {
    platform: 'mac',
    csp: "default-src 'self'; script-src 'self'; worker-src 'self' blob:; style-src 'self' 'unsafe-inline'; img-src 'self' mdvapp: https: http: data: blob:; media-src 'self' mdvapp: https: http: data: blob:; font-src 'self' data:; connect-src 'self' mdvapp:; object-src 'none'; base-uri 'none'; form-action 'none'",
  },
});

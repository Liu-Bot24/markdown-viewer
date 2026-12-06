// Bundle the desktop renderer (app, render worker, styles) into dist/renderer.
import path from 'node:path';
import { buildRenderer } from '../packages/core/scripts/build-renderer.mjs';

const root = path.resolve(import.meta.dirname, '..');
await buildRenderer({
  entry: path.join(root, 'src/renderer/app-desktop.js'),
  css: path.join(root, 'packages/core/src/ui/styles/app.css'),
  outDir: path.join(root, 'dist', 'renderer'),
  target: 'chrome130',
  html: {
    csp: "default-src 'self'; script-src 'self'; worker-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' mdvfile: https: http: data: blob:; media-src 'self' mdvfile: https: http: data: blob:; font-src 'self' data:; connect-src 'self' mdvfile:; object-src 'none'; base-uri 'none'; form-action 'none'",
  },
});

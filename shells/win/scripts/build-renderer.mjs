// Bundle the Windows Tauri renderer (app, render worker, styles) into dist/renderer-win.
// Pass --dev to keep sourcemaps; release builds omit .map files to minimize embedded binary size.
import path from 'node:path';
import { buildRenderer } from '../../../packages/core/scripts/build-renderer.mjs';

const winDir = path.resolve(import.meta.dirname, '..');
const root = path.resolve(winDir, '..', '..');
const dev = process.argv.includes('--watch') || process.argv.includes('--dev');
await buildRenderer({
  entry: path.join(winDir, 'renderer/app-win.js'),
  css: path.join(root, 'packages/core/src/ui/styles/app.css'),
  outDir: path.join(root, 'dist', 'renderer-win'),
  target: 'chrome130',
  sourcemap: dev ? 'linked' : false,
  html: { platform: 'win' },
});

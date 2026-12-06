// Bundle the Windows Tauri renderer (app, render worker, styles) into dist/renderer-win.
// Pass --dev to keep sourcemaps; release builds omit .map files to minimize embedded binary size.
import * as esbuild from 'esbuild';
import fs from 'node:fs';
import path from 'node:path';
import { createRequire } from 'node:module';

const winDir = path.resolve(import.meta.dirname, '..');
const root = path.resolve(winDir, '..', '..');
const out = path.join(root, 'dist', 'renderer-win');
const require = createRequire(import.meta.url);
const watch = process.argv.includes('--watch');
const dev = watch || process.argv.includes('--dev');

fs.rmSync(out, { recursive: true, force: true });
fs.mkdirSync(out, { recursive: true });

// One KaTeX copy for the whole bundle (the plugin pins an older nested version).
const katexDir = path.dirname(require.resolve('katex/package.json'));
const common = {
  bundle: true,
  target: 'chrome130',
  minify: !watch,
  sourcemap: dev ? 'linked' : false,
  legalComments: 'none',
  alias: { katex: katexDir },
  logLevel: 'warning',
};

const builds = [
  {
    ...common,
    entryPoints: { app: path.join(winDir, 'renderer/app-win.js') },
    outdir: out,
    format: 'esm',
    splitting: true,
    chunkNames: 'chunks/[name]-[hash]',
  },
  {
    ...common,
    entryPoints: { worker: path.join(root, 'packages/core/src/render/worker.js') },
    outdir: out,
    format: 'esm',
  },
  {
    ...common,
    entryPoints: { app: path.join(root, 'packages/core/src/ui/styles/app.css') },
    outdir: out,
    loader: { '.woff2': 'file', '.woff': 'file', '.ttf': 'file' },
    assetNames: 'fonts/[name]-[hash]',
  },
];

fs.copyFileSync(path.join(winDir, 'renderer/index.html'), path.join(out, 'index.html'));

if (watch) {
  for (const b of builds) (await esbuild.context(b)).watch();
  console.log('watching…');
} else {
  const t0 = Date.now();
  await Promise.all(builds.map((b) => esbuild.build(b)));
  console.log(`renderer built in ${Date.now() - t0} ms -> ${path.relative(root, out)}`);
}

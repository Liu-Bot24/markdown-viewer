// Shared esbuild driver for all four renderer bundles (Electron, Win Tauri, Mac WKWebView, Web).
import * as esbuild from 'esbuild';
import fs from 'node:fs';
import path from 'node:path';
import { createRequire } from 'node:module';

const require = createRequire(import.meta.url);
const katexDir = path.dirname(require.resolve('katex/package.json'));
const CORE = path.resolve(import.meta.dirname, '..');

export async function buildRenderer({ entry, css, outDir, target, sourcemap = 'linked', html, extraCopy = [], label = 'renderer' }) {
  const watch = process.argv.includes('--watch');
  fs.rmSync(outDir, { recursive: true, force: true });
  fs.mkdirSync(outDir, { recursive: true });
  const common = {
    bundle: true,
    target,
    minify: !watch,
    sourcemap,
    legalComments: 'none',
    alias: { katex: katexDir },
    logLevel: 'warning',
  };
  const builds = [
    { ...common, entryPoints: { app: entry }, outdir: outDir, format: 'esm', splitting: true, chunkNames: 'chunks/[name]-[hash]' },
    { ...common, entryPoints: { worker: path.join(CORE, 'src/render/worker.js') }, outdir: outDir, format: 'esm' },
    { ...common, entryPoints: { app: css }, outdir: outDir, loader: { '.woff2': 'file', '.woff': 'file', '.ttf': 'file' }, assetNames: 'fonts/[name]-[hash]' },
  ];
  if (html) {
    const tpl = fs.readFileSync(path.join(CORE, 'src/ui/desktop.html'), 'utf8');
    const rendered = tpl
      .replace('<!--PLATFORM-->', html.platform ? ` data-platform="${html.platform}"` : '')
      .replace('<!--CSP-->', html.csp ? `\n    <meta http-equiv="Content-Security-Policy" content="${html.csp}" />` : '');
    fs.writeFileSync(path.join(outDir, 'index.html'), rendered);
  }
  // [from, to, optional]: a missing required file fails the build
  for (const [from, to, optional] of extraCopy) {
    if (optional && !fs.existsSync(from)) continue;
    const dest = path.join(outDir, to);
    fs.mkdirSync(path.dirname(dest), { recursive: true });
    fs.copyFileSync(from, dest);
  }
  if (watch) {
    for (const b of builds) (await esbuild.context(b)).watch();
    console.log('watching…');
  } else {
    const t0 = Date.now();
    await Promise.all(builds.map((b) => esbuild.build(b)));
    console.log(`${label} built in ${Date.now() - t0} ms -> ${path.relative(process.cwd(), outDir)}`);
  }
}

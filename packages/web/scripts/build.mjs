// Bundle the web front end into packages/web/dist/public (served by the server).
import path from 'node:path';
import { buildRenderer } from '../../core/scripts/build-renderer.mjs';

const web = path.resolve(import.meta.dirname, '..');
const root = path.resolve(web, '..', '..');
await buildRenderer({
  entry: path.join(web, 'src/shell/app-web.js'),
  css: path.join(web, 'src/shell/web.css'),
  outDir: path.join(web, 'dist', 'public'),
  target: ['chrome110', 'safari16', 'firefox115'],
  label: 'web front end',
  extraCopy: [
    [path.join(web, 'src/shell/index.html'), 'index.html'],
    [path.join(web, 'src/shell/login.html'), 'login.html'],
    [path.join(web, 'src/shell/login.js'), 'assets/login.js'],
    [path.join(web, 'src/shell/login.css'), 'assets/login.css'],
    [path.join(root, 'assets/icon.png'), 'icon.png', true],
  ],
});

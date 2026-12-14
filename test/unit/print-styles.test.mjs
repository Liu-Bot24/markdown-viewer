// PDF export prints the page with its print styles: they must show only the document and keep
// the light palette whatever the window's theme.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';

const STYLES = path.resolve(import.meta.dirname, '..', '..', 'packages', 'core', 'src', 'ui', 'styles');
const css = Object.fromEntries(fs.readdirSync(STYLES).filter((f) => f.endsWith('.css')).map((f) => [f, fs.readFileSync(path.join(STYLES, f), 'utf8')]));

test('every dark palette is limited to the screen, so printing stays light', () => {
  for (const [name, text] of Object.entries(css)) {
    for (const m of text.matchAll(/@media([^{]*prefers-color-scheme:\s*dark[^{]*)\{/g)) {
      assert.match(m[1], /\bscreen\b/, `${name}: ${m[0].trim()}`);
    }
  }
});

test('the print styles hide the app around the document and lay out an A4 page', () => {
  const app = css['app.css'];
  const print = app.slice(app.indexOf('@media print'));
  assert.ok(print.length < app.length, 'app.css has an @media print block');
  for (const sel of ['#topbar', '#toolbar', '#sidebar', '#outline', '#peek', '#statusbar', '.doc-editor', '.doc-root:not(.active)']) {
    assert.ok(print.includes(sel), `print hides ${sel}`);
  }
  assert.match(app, /@page\s*\{[^}]*size:\s*A4/);
  // lazily laid-out chunks of big documents must print in full
  assert.match(print, /\.mdv-chunk\s*\{\s*content-visibility:\s*visible/);
});

import { test } from 'node:test';
import assert from 'node:assert/strict';
import { JSDOM } from 'jsdom';
import { platform, isMac, isMod, fileManagerName, revealLabel, shortcut, applyPlatformUI } from '../../packages/core/src/ui/platform.js';

function withPlatform(p, fn) {
  const prev = globalThis.window;
  globalThis.window = p ? { mdv: { caps: { platform: p } } } : { mdv: {} };
  try {
    return fn();
  } finally {
    if (prev === undefined) delete globalThis.window;
    else globalThis.window = prev;
  }
}

test('platform defaults to win when caps.platform is absent', () => {
  withPlatform(null, () => {
    assert.equal(platform(), 'win');
    assert.equal(isMac(), false);
    assert.equal(fileManagerName(), '资源管理器');
    assert.equal(revealLabel(), '在资源管理器中显示');
    assert.equal(revealLabel('打开'), '在资源管理器中打开');
    assert.equal(shortcut('Ctrl+Shift+O'), 'Ctrl+Shift+O');
    assert.equal(shortcut('Alt+←'), 'Alt+←');
    assert.equal(isMod({ ctrlKey: true, metaKey: false }), true);
    assert.equal(isMod({ ctrlKey: false, metaKey: true }), false);
  });
});

test('mac platform uses Finder labels, Cmd modifier, and macOS shortcut glyphs', () => {
  withPlatform('mac', () => {
    assert.equal(platform(), 'mac');
    assert.equal(isMac(), true);
    assert.equal(fileManagerName(), '访达');
    assert.equal(revealLabel(), '在访达中显示');
    assert.equal(revealLabel('显示目标'), '在访达中显示目标');
    assert.equal(shortcut('Ctrl+O'), '⌘O');
    assert.equal(shortcut('Ctrl+Shift+O'), '⇧⌘O');
    assert.equal(shortcut('Ctrl+Alt+C'), '⌥⌘C');
    assert.equal(shortcut('Ctrl+W'), '⌘W');
    assert.equal(shortcut('Alt+←'), '⌘[');
    assert.equal(shortcut('Alt+→'), '⌘]');
    // macOS desktop uses Cmd (metaKey), not Ctrl (which is system right-click)
    assert.equal(isMod({ ctrlKey: false, metaKey: true }), true);
    assert.equal(isMod({ ctrlKey: true, metaKey: false }), false);
  });
});

test('web platform accepts both Ctrl and Cmd modifiers while keeping Windows-style hints', () => {
  withPlatform('web', () => {
    assert.equal(platform(), 'web');
    assert.equal(isMac(), false);
    assert.equal(shortcut('Ctrl+O'), 'Ctrl+O');
    assert.equal(isMod({ ctrlKey: true, metaKey: false }), true);
    assert.equal(isMod({ ctrlKey: false, metaKey: true }), true);
    assert.equal(isMod({ ctrlKey: false, metaKey: false }), false);
  });
});

test('applyPlatformUI sets data-platform and rewrites shortcut titles on mac', () => {
  const dom = new JSDOM(`<!doctype html><html><body>
    <button id="b1" title="后退 (Alt+←)"></button>
    <button id="b2" title="打开文件 (Ctrl+O)"></button>
    <button id="b3" title="并排预览 (Ctrl+Shift+E)"></button>
  </body></html>`);

  withPlatform('mac', () => {
    applyPlatformUI(dom.window.document);
    assert.equal(dom.window.document.documentElement.dataset.platform, 'mac');
    assert.equal(dom.window.document.getElementById('b1').getAttribute('title'), '后退 (⌘[)');
    assert.equal(dom.window.document.getElementById('b2').getAttribute('title'), '打开文件 (⌘O)');
    assert.equal(dom.window.document.getElementById('b3').getAttribute('title'), '并排预览 (⇧⌘E)');
  });
});

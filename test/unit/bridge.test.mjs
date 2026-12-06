import { test } from 'node:test';
import assert from 'node:assert/strict';
import { JSDOM } from 'jsdom';
import { encodeLocalRoute, decodeLocalRoute } from '../../packages/bridge/src/paths-url.js';
import { createBridge, menuKeyOf } from '../../packages/bridge/src/bridge.js';
import { toLocalResourceUrl, resourceUrlToPath, setPathHooks, setPosixFileUrls } from '../../packages/core/src/shared/paths.js';

test('paths-url round-trips Windows drive, UNC, and POSIX paths with special characters', () => {
  const cases = [
    ['D:\\a b\\#\\🍎 note.md', '/@file/D%3A/a%20b/%23/%F0%9F%8D%8E%20note.md'],
    ['C:\\dir\\100% + a\'b.png', '/@file/C%3A/dir/100%25%20%2B%20a\'b.png'],
    ['\\\\nas\\share\\图片\\a b.jpg', '/@file/@unc/nas/share/%E5%9B%BE%E7%89%87/a%20b.jpg'],
    ['/Users/alice/中文 目录/sub#dir/pic.png', '/@file/Users/alice/%E4%B8%AD%E6%96%87%20%E7%9B%AE%E5%BD%95/sub%23dir/pic.png'],
  ];
  for (const [nativePath, expectedRoute] of cases) {
    const route = encodeLocalRoute('/@file', nativePath);
    assert.equal(route, expectedRoute);
    assert.equal(decodeLocalRoute('/@file', route), nativePath);
  }
});

test('paths-url rejects relative paths and ".." traversal segments', () => {
  assert.equal(encodeLocalRoute('/@file', 'relative/a.md'), null);
  assert.equal(encodeLocalRoute('/@file', 'D:\\a\\..\\b.md'), null);
  assert.equal(encodeLocalRoute('/@file', '/Users/a/../secret'), null);
  assert.equal(decodeLocalRoute('/@file', '/@file/Users/a/..'), null);
  assert.equal(decodeLocalRoute('/@file', '/@file/D%3A/%2e%2e/secret'), null);
  assert.equal(decodeLocalRoute('/@file', '/@file/@unc/onlyhost'), null);
});

test('createBridge: listDir filters, natural-sorts, pages 2000 items, and emits yearMarks', async () => {
  const dom = new JSDOM('<!doctype html><html><body><div id="drop-overlay"></div></body></html>', {
    url: 'http://mdv.localhost/index.html',
  });
  let listCalls = 0;
  const rawEntries = [
    { name: 'subdir', isDir: true },
    { name: '2020-02-01_a.jpg', isDir: false, size: 100, mtimeMs: 20 },
    { name: '2019-01-01_b.jpg', isDir: false, size: 200, mtimeMs: 10 },
    { name: '2021-03-01_c.md', isDir: false, size: 50, mtimeMs: 30 },
  ];
  for (let i = 0; i < 2005; i++) {
    rawEntries.push({ name: `2022-05-01_${String(i).padStart(4, '0')}.jpg`, isDir: false, size: 10, mtimeMs: 40 });
  }

  let emitFromNative = null;
  const transport = {
    async invoke(ch, args) {
      if (ch === 'fs:list') {
        listCalls++;
        return { ok: true, entries: rawEntries };
      }
      if (ch === 'fs:kinds') {
        // Simulate a folder named '#' and a real file inside it.
        return args[0].map((p) => (p.endsWith('\\#') || p.endsWith('\\#\\') || p.endsWith('01_个人私聊\\') ? 'dir' : p.endsWith('2026-09_001.md') ? 'file' : null));
      }
      return null;
    },
    onEvent(cb) {
      emitFromNative = cb;
    },
  };

  const fetchImpl = async (url) => ({
    ok: true,
    headers: new Map([
      ['X-Mdv-Mtime', '12345'],
      ['X-Mdv-Size', '5'],
      ['X-Mdv-Hash', 'abc123'],
    ]),
    async arrayBuffer() {
      return new Uint8Array([104, 101, 108, 108, 111]).buffer;
    },
  });

  try {
    const { mdv } = createBridge({
      transport,
      platform: 'win',
      targetWindow: dom.window,
      targetDocument: dom.window.document,
      fetchImpl,
    });

    // Tree listing (details=false, all=false): only dirs + .md
    const tree = await mdv.listDir('D:\\photos');
    assert.equal(tree.ok, true);
    assert.equal(tree.entries.length, 2);
    assert.equal(tree.entries[0].path, 'D:\\photos\\subdir');
    assert.equal(tree.entries[1].path, 'D:\\photos\\2021-03-01_c.md');

    // Folder page listing (details=true, all=true): sorted, paged, yearMarks, cached on page 2
    const p1 = await mdv.listDir('D:\\photos', { details: true, all: true, offset: 0 });
    assert.equal(p1.ok, true);
    assert.equal(p1.entries.length, 2000);
    assert.equal(p1.total, rawEntries.length);
    assert.equal(p1.more, true);
    assert.equal(p1.entries[0].name, 'subdir');
    assert.equal(p1.entries[1].name, '2019-01-01_b.jpg');
    assert.ok(p1.marks.some((m) => m.label === '2019'));
    assert.ok(p1.marks.some((m) => m.label === '2022'));

    const beforePage2 = listCalls;
    const p2 = await mdv.listDir('D:\\photos', { details: true, all: true, offset: 2000 });
    assert.equal(listCalls, beforePage2, 'page 2 served from cache');
    assert.equal(p2.entries.length, rawEntries.length - 2000);
    assert.equal(p2.more, false);
    assert.equal('marks' in p2, false);

    // resolveLink prefers file over '#' directory
    const link = await mdv.resolveLink(
      'X:\\示例月报\\2026-09\\月报.md',
      encodeURI('../../示例归档/01_个人私聊/#/聊天记录/2026-09_001.md#msg-1'),
    );
    assert.deepEqual(link, {
      kind: 'local',
      path: 'X:\\示例归档\\01_个人私聊\\#\\聊天记录\\2026-09_001.md',
      anchor: 'msg-1',
      exists: true,
      isDir: false,
    });

    // readFile uses /@read and parses headers
    const rf = await mdv.readFile('X:\\docs\\a.md');
    assert.equal(rf.ok, true);
    assert.equal(rf.mtimeMs, 12345);
    assert.equal(rf.size, 5);
    assert.equal(rf.hash, 'abc123');
    assert.equal(new TextDecoder().decode(rf.bytes), 'hello');

    // Path hooks round-trip through /@file
    const u = toLocalResourceUrl('X:\\docs\\图片\\a.png');
    assert.equal(u, '/@file/X%3A/docs/%E5%9B%BE%E7%89%87/a.png');
    assert.equal(resourceUrlToPath(u), 'X:\\docs\\图片\\a.png');

    // drag-state toggles drop-overlay
    const overlay = dom.window.document.getElementById('drop-overlay');
    emitFromNative('drag-state', { over: true });
    assert.equal(overlay.classList.contains('show'), true);
    emitFromNative('drag-state', { over: false });
    assert.equal(overlay.classList.contains('show'), false);

    // menu event dispatches (cmd, arg)
    let gotMenu = null;
    mdv.onMenu((cmd, arg) => (gotMenu = [cmd, arg]));
    emitFromNative('menu', { cmd: 'zoom-changed', arg: 1.25 });
    assert.deepEqual(gotMenu, ['zoom-changed', 1.25]);
  } finally {
    setPathHooks(null);
  }
});

test('paths-url on macOS keeps backslashes and drive-like or @unc names inside POSIX paths', () => {
  const posix = { posix: true };
  for (const p of ['/Users/me/A\\B.md', '/Users/me/dir\\/x.md', '/@unc/host/share/x.md', '/D:/notes.md']) {
    const route = encodeLocalRoute('/@read', p, posix);
    assert.ok(route, p);
    assert.equal(decodeLocalRoute('/@read', route, posix), p);
  }
  assert.equal(encodeLocalRoute('/@read', '/Users/me/A\\B.md', posix), '/@read/Users/me/A%5CB.md');
  assert.equal(encodeLocalRoute('/@read', 'D:\\x.md', posix), null);
  assert.equal(decodeLocalRoute('/@file', '/@file/Users/a%2Fb', posix), null, 'a decoded "/" would change the path');
  assert.equal(decodeLocalRoute('/@file', '/@file/D%3A/a%5Cb'), null, 'a decoded "\\" would change a Windows path');
});

test('createBridge on macOS reads, lists and maps media with the exact POSIX path', async () => {
  const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'mdvapp://app/index.html' });
  const fetched = [];
  const transport = {
    async invoke(ch) {
      if (ch === 'fs:list') return { ok: true, entries: [{ name: 'n.md', isDir: false }] };
      return null;
    },
  };
  const fetchImpl = async (url) => {
    fetched.push(url);
    return { ok: true, headers: new Map(), async arrayBuffer() { return new ArrayBuffer(0); } };
  };
  try {
    const { mdv } = createBridge({ transport, platform: 'mac', targetWindow: dom.window, targetDocument: dom.window.document, fetchImpl });
    await mdv.readFile('/Users/me/A\\B.md');
    assert.deepEqual(fetched, ['/@read/Users/me/A%5CB.md']);
    const list = await mdv.listDir('/Users/me/dir\\');
    assert.equal(list.entries[0].path, '/Users/me/dir\\/n.md');
    const u = toLocalResourceUrl('/Users/me/A\\B.png');
    assert.equal(resourceUrlToPath(u), '/Users/me/A\\B.png');
  } finally {
    setPathHooks(null);
    setPosixFileUrls(false);
  }
});

test('menuKeyOf names keydowns the way menu accelerators are written', () => {
  const k = (o) => menuKeyOf({ key: '', code: '', ctrlKey: false, altKey: false, shiftKey: false, ...o });
  assert.equal(k({ key: 'B', code: 'KeyB', ctrlKey: true, shiftKey: true }), 'Ctrl+Shift+B');
  assert.equal(k({ key: 'b', code: 'KeyB', ctrlKey: true }), 'Ctrl+B');
  assert.equal(k({ key: 'и', code: 'KeyB', ctrlKey: true }), 'Ctrl+B', 'non-Latin layout falls back to the key position');
  assert.equal(k({ key: 'ArrowLeft', code: 'ArrowLeft', altKey: true }), 'Alt+Left');
  assert.equal(k({ key: 'F5', code: 'F5' }), 'F5');
  assert.equal(k({ key: 'F3', code: 'F3', shiftKey: true }), 'Shift+F3');
  assert.equal(k({ key: '=', code: 'Equal', ctrlKey: true }), 'Ctrl+Equal');
  assert.equal(k({ key: '+', code: 'Equal', ctrlKey: true, shiftKey: true }), 'Ctrl+Plus');
  assert.equal(k({ key: '+', code: 'NumpadAdd', ctrlKey: true }), 'Ctrl+Plus');
  assert.equal(k({ key: '0', code: 'Digit0', ctrlKey: true }), 'Ctrl+0');
  assert.equal(k({ key: 'e', code: 'KeyE', altKey: true }), 'Alt+E');
  assert.equal(k({ key: 'Tab', code: 'Tab', ctrlKey: true }), null);
  // Input without a scan code has an empty `code`.
  assert.equal(k({ key: '=', ctrlKey: true }), 'Ctrl+Equal');
  assert.equal(k({ key: '+', ctrlKey: true, shiftKey: true }), 'Ctrl+Plus');
  assert.equal(k({ key: '0', ctrlKey: true }), 'Ctrl+0');
  assert.equal(k({ key: 'F5' }), 'F5');
  assert.equal(k({ key: 'ArrowRight', altKey: true }), 'Alt+Right');
  // With a scan code, the physical key decides: Shift+1 is still "1", not "!".
  assert.equal(k({ key: '!', code: 'Digit1', ctrlKey: true, shiftKey: true }), 'Ctrl+Shift+1');
});

test('createBridge forwards only menu shortcuts the page left unhandled', async () => {
  const dom = new JSDOM('<!doctype html><html><body><input id="i"></body></html>', { url: 'http://tauri.localhost/' });
  const sent = [];
  const transport = {
    async invoke(ch, args) {
      if (ch === 'menu:keys') return ['Ctrl+Shift+B', 'F5', 'Ctrl+Home'];
      if (ch === 'menu:key') sent.push(args[0]);
      return null;
    },
  };
  try {
    createBridge({ transport, platform: 'win', forwardMenuKeys: true, targetWindow: dom.window, targetDocument: dom.window.document });
    await new Promise((r) => setTimeout(r, 0));
    const press = (init, target = dom.window.document.body) => {
      const ev = new dom.window.KeyboardEvent('keydown', { bubbles: true, cancelable: true, ...init });
      target.dispatchEvent(ev);
      return ev.defaultPrevented;
    };
    assert.equal(press({ key: 'B', code: 'KeyB', ctrlKey: true, shiftKey: true }), true);
    assert.equal(press({ key: 'F5', code: 'F5' }), true);
    assert.equal(press({ key: 'x', code: 'KeyX', ctrlKey: true, altKey: true }), false, 'not a menu shortcut');
    assert.equal(press({ key: 'c', code: 'KeyC', ctrlKey: true }), false, 'editing keys stay with the page');
    // A handler that already took the key (an editor moving its cursor) keeps it.
    const input = dom.window.document.getElementById('i');
    input.addEventListener('keydown', (e) => e.preventDefault(), { once: true });
    assert.equal(press({ key: 'Home', code: 'Home', ctrlKey: true }, input), true);
    // Typing through an IME is never a shortcut.
    press({ key: 'F5', code: 'F5', isComposing: true });
    assert.deepEqual(sent, ['Ctrl+Shift+B', 'F5']);
  } finally {
    setPathHooks(null);
  }
});
// Generic desktop bridge implementing window.mdv over a thin native transport.
// Shared by shells/mac (WKWebView) and shells/win (Tauri 2 / WebView2).
import { isMarkdownPath, resolveHref, setPathHooks, setPosixFileUrls, sepOf, yearMarks } from '../../core/src/shared/paths.js';
import { naturalCompare } from '../../core/src/ui/util.js';
import { encodeLocalRoute, decodeLocalRoute } from './paths-url.js';

const LIST_PAGE = 2000;

// Physical key (KeyboardEvent.code) or produced key (KeyboardEvent.key) -> accelerator key name.
const NAMED_CODES = {
  Equal: 'Equal',
  Minus: 'Minus',
  NumpadAdd: 'Plus',
  NumpadSubtract: 'Minus',
  ArrowLeft: 'Left',
  ArrowRight: 'Right',
  Home: 'Home',
  End: 'End',
};
const NAMED_KEYS = { '=': 'Equal', '+': 'Plus', '-': 'Minus', ArrowLeft: 'Left', ArrowRight: 'Right', Home: 'Home', End: 'End' };
const FKEY_RE = /^F([1-9]|1[0-9]|2[0-4])$/;

/**
 * A keydown as a menu accelerator string: modifiers in Ctrl, Alt, Shift order, then the key
 * ("Ctrl+Shift+B", "Alt+Left", "F5", "Ctrl+Plus"). Null for keys no menu shortcut uses.
 * `code` is empty for input that carries no scan code (some remote-desktop and automation
 * tools), so every branch also accepts the produced `key`.
 */
export function menuKeyOf(e) {
  const code = e.code || '';
  const ch = e.key || '';
  let key = null;
  if (/^[a-zA-Z]$/.test(ch)) key = ch.toUpperCase(); // follows the keyboard layout, like Windows' VK codes
  else if (/^Key[A-Z]$/.test(code)) key = code.slice(3); // non-Latin layouts
  else if (/^Digit[0-9]$/.test(code)) key = code.slice(5);
  else if (!code && /^[0-9]$/.test(ch)) key = ch;
  else if (FKEY_RE.test(code)) key = code;
  else if (FKEY_RE.test(ch)) key = ch;
  else key = NAMED_CODES[code] || (!code && NAMED_KEYS[ch]) || null;
  if (!key) return null;
  let shift = e.shiftKey;
  if (key === 'Equal' && shift) key = 'Plus'; // Ctrl and the "+" on the "=" key
  if (key === 'Plus') shift = false;
  return [e.ctrlKey && 'Ctrl', e.altKey && 'Alt', shift && 'Shift', key].filter(Boolean).join('+');
}

/**
 * Install window.mdv and path hooks backed by `transport`.
 *
 * @param {object} opts
 * @param {{ invoke(ch: string, args: any[]): Promise<any>, onEvent?(cb: (ch: string, payload: any) => void): void }} opts.transport
 * @param {'win' | 'mac'} opts.platform
 * @param {object} [opts.caps]
 * @param {string} [opts.resourceBase] Optional origin prefix for /@file and /@read (default '' = same-origin).
 * @param {boolean} [opts.nativeEditFallback] Use JS execCommand + native clipboard:read when shell lacks native webview cut/copy/paste.
 * @param {boolean} [opts.forwardMenuKeys] Forward menu shortcuts the page leaves unhandled to the shell (WebView2 keeps them in the page).
 */
export function createBridge({
  transport,
  platform = 'win',
  caps = {},
  resourceBase = '',
  nativeEditFallback = false,
  forwardMenuKeys = false,
  targetWindow = typeof window !== 'undefined' ? window : null,
  targetDocument = typeof document !== 'undefined' ? document : null,
  fetchImpl = typeof fetch !== 'undefined' ? fetch : null,
}) {
  const base = resourceBase.replace(/\/+$/, '');
  // macOS paths are POSIX: only '/' separates, and '\' is an ordinary file-name character.
  const posix = platform === 'mac';
  const route = { posix };
  setPosixFileUrls(posix);
  const listeners = {
    'open-targets': new Set(),
    menu: new Set(),
    'file-changed': new Set(),
    'drag-state': new Set(),
  };

  function emit(ch, payload) {
    if (ch === 'drag-state' && targetDocument) {
      const overlay = targetDocument.getElementById('drop-overlay');
      if (overlay) overlay.classList.toggle('show', Boolean(payload && payload.over));
    }
    const set = listeners[ch];
    if (!set) return;
    for (const h of [...set]) {
      try {
        if (ch === 'menu') h(payload.cmd, payload.arg);
        else h(payload);
      } catch (e) {
        console.error('mdv emit error', ch, e);
      }
    }
  }

  if (targetWindow) targetWindow.__mdvEmit = emit;
  if (transport.onEvent) transport.onEvent(emit);

  function on(ch, handler) {
    const set = listeners[ch];
    set.add(handler);
    return () => set.delete(handler);
  }

  function native(ch, ...args) {
    return transport.invoke(ch, args);
  }

  const baseUrlObj = base ? new URL(base + '/') : null;

  setPathHooks({
    resourceUrl: (p) => {
      const r = encodeLocalRoute('/@file', p, route);
      return r ? base + r : null;
    },
    resourcePath: (url) => {
      if (!url) return null;
      try {
        const ref = targetWindow && targetWindow.location ? targetWindow.location.href : 'http://localhost/';
        const u = new URL(url, ref);
        if (baseUrlObj) {
          if (u.protocol !== baseUrlObj.protocol || u.host !== baseUrlObj.host) return null;
        } else if (targetWindow && targetWindow.location) {
          if (u.protocol !== targetWindow.location.protocol || u.host !== targetWindow.location.host) return null;
        }
        return decodeLocalRoute('/@file', u.pathname, route);
      } catch {
        return null;
      }
    },
  });

  // Cache sorted directory listings for paginated folder views (LRU of 10).
  const listCache = new Map();
  function cacheSet(key, val) {
    if (listCache.has(key)) listCache.delete(key);
    listCache.set(key, val);
    if (listCache.size > 10) listCache.delete(listCache.keys().next().value);
  }

  const mdv = {
    caps: { edition: 'desktop', platform, ...caps },

    getState: () => native('state:get'),
    patchState: (partial) => native('state:patch', partial),
    addRecent: (p) => native('recent:add', p),
    removeRecent: (p) => native('recent:remove', p),
    ready: () => native('renderer:ready'),

    async readFile(p) {
      const readRoute = encodeLocalRoute('/@read', p, route);
      if (!readRoute) return { ok: false, code: 'ENOENT', message: 'invalid path' };
      let res;
      try {
        res = await fetchImpl(base + readRoute, { cache: 'no-store' });
      } catch (e) {
        return { ok: false, code: 'EIO', message: String(e?.message || e) };
      }
      if (!res.ok) {
        try {
          return await res.json();
        } catch {
          return { ok: false, code: 'EIO' };
        }
      }
      const bytes = new Uint8Array(await res.arrayBuffer());
      const mtimeMs = Number(res.headers.get('X-Mdv-Mtime'));
      const size = Number(res.headers.get('X-Mdv-Size'));
      const hash = res.headers.get('X-Mdv-Hash') || '';
      return { ok: true, bytes, mtimeMs, size, hash };
    },

    writeFile: (p, opts = {}) =>
      native('fs:write', p, {
        text: opts.text,
        encoding: opts.encoding,
        expectHash: opts.expectHash ?? null,
        allowConflict: !!opts.allowConflict,
        allowLossy: !!opts.allowLossy,
      }),

    stat: (p) => native('fs:stat', p),

    async listDir(dir, opts = {}) {
      const details = !!opts.details;
      const offset = Math.max(0, Number(opts.offset) || 0);
      const cacheKey = dir + '\0' + (opts.all ? '1' : '0');

      let allEntries = null;
      if (details && offset > 0 && listCache.has(cacheKey)) {
        allEntries = listCache.get(cacheKey);
      } else {
        const r = await native('fs:list', dir, details);
        if (!r || !r.ok) return { ok: false, code: (r && r.code) || 'EIO', entries: [] };
        const ends = posix ? dir.endsWith('/') : dir.endsWith('/') || dir.endsWith('\\');
        const prefix = ends ? dir : dir + (posix ? '/' : sepOf(dir));
        const out = [];
        for (const e of r.entries || []) {
          const isDir = !!e.isDir;
          const isMd = !isDir && isMarkdownPath(e.name);
          if (!isDir && !isMd && !opts.all) continue;
          const item = { name: e.name, path: prefix + e.name, isDir, isMd };
          if (details && !isDir) {
            if (e.size != null) item.size = e.size;
            if (e.mtimeMs != null) item.mtimeMs = e.mtimeMs;
          }
          out.push(item);
        }
        if (!details) return { ok: true, entries: out };
        out.sort((a, b) => (a.isDir !== b.isDir ? (a.isDir ? -1 : 1) : naturalCompare(a.name, b.name)));
        cacheSet(cacheKey, out);
        allEntries = out;
      }

      const page = allEntries.slice(offset, offset + LIST_PAGE);
      return {
        ok: true,
        entries: page,
        total: allEntries.length,
        more: offset + LIST_PAGE < allEntries.length,
        offset,
        paged: true,
        ...(offset ? {} : { marks: yearMarks(allEntries) }),
      };
    },

    async resolveLink(baseFile, href) {
      const r = resolveHref(href, baseFile);
      if (r.kind !== 'local') return r;
      const kinds = await native(
        'fs:kinds',
        r.candidates.map((c) => c.path),
      );
      if (Array.isArray(kinds)) {
        // File wins over directory (e.g. a folder named '#').
        for (let i = 0; i < r.candidates.length; i++) {
          if (kinds[i] === 'file') {
            const c = r.candidates[i];
            return { kind: 'local', path: c.path, anchor: c.anchor, exists: true, isDir: false };
          }
        }
        for (let i = r.candidates.length - 1; i >= 0; i--) {
          if (kinds[i] === 'dir') {
            const c = r.candidates[i];
            return { kind: 'local', path: c.path, anchor: c.anchor, exists: true, isDir: true };
          }
        }
      }
      const c = r.candidates[0];
      return { kind: 'local', path: c.path, anchor: c.anchor, exists: false, isDir: false };
    },

    watch: (p) => native('fs:watch', p),
    unwatch: (p) => native('fs:unwatch', p),

    openExternal: (url) => native('shell:openExternal', url),
    reveal: (p) => native('shell:reveal', p),
    openPath: (p) => native('shell:openPath', p),
    openWith: (p) => native('shell:openWith', p),
    copyText: (t) => native('clipboard:write', String(t)),
    openDialog: (kind) => native('dialog:open', kind),
    contextMenu: (items) => native('menu:context', items),
    ask: (opts) => native('dialog:ask', opts),
    closeWindow: () => native('win:close'),
    // Asks where to save, then prints the page with its print styles to that PDF file.
    // Resolves { ok, path } | { ok: false, code: 'ECANCELED' | 'EIO', message }.
    exportPdf: (opts) => native('pdf:export', opts),

    async editNative(cmd) {
      if (!nativeEditFallback || !targetDocument) return native('edit:native', cmd);
      if (cmd === 'cut' || cmd === 'copy') {
        try {
          targetDocument.execCommand(cmd);
        } catch {
          /* ignore */
        }
        return true;
      }
      if (cmd === 'paste') {
        const text = await native('clipboard:read');
        if (typeof text === 'string' && text.length) {
          try {
            targetDocument.execCommand('insertText', false, text);
          } catch {
            /* ignore */
          }
        }
        return true;
      }
      return false;
    },

    zoomStep: (dir) => native('zoom:step', dir),
    getZoom: () => native('zoom:get'),
    // Drag-and-drop is handled natively by WKWebView / Tauri.
    pathForFile: () => '',

    onOpenTargets: (h) => on('open-targets', h),
    onMenu: (h) => on('menu', h),
    onFileChanged: (h) => on('file-changed', h),
  };

  if (targetWindow) targetWindow.mdv = mdv;

  // Ctrl+Tab / Ctrl+Shift+Tab switches tabs.
  if (targetDocument && targetDocument.addEventListener) {
    targetDocument.addEventListener('keydown', (e) => {
      if (e.ctrlKey && !e.metaKey && !e.altKey && e.key === 'Tab') {
        e.preventDefault();
        emit('menu', { cmd: e.shiftKey ? 'prev-tab' : 'next-tab' });
      }
    });
  }

  // WebView2 keeps keystrokes inside the page, so the window's menu shortcuts never fire by
  // themselves. Forward the ones nothing in the page handled: this listener runs after the
  // page's own, which is also when Electron runs menu accelerators.
  if (forwardMenuKeys && targetWindow && targetWindow.addEventListener) {
    let keys = null;
    native('menu:keys').then(
      (list) => {
        keys = new Set(Array.isArray(list) ? list : []);
      },
      () => {},
    );
    targetWindow.addEventListener('keydown', (e) => {
      if (!keys || e.defaultPrevented || e.isComposing) return;
      const key = menuKeyOf(e);
      if (key && keys.has(key)) {
        e.preventDefault();
        native('menu:key', key);
      }
    });
  }

  // Cmd/Ctrl + wheel zooms, throttled to ~150ms.
  if (targetWindow && targetWindow.addEventListener) {
    let lastZoomAt = 0;
    targetWindow.addEventListener(
      'wheel',
      (e) => {
        if (!(e.metaKey || e.ctrlKey) || e.deltaY === 0) return;
        e.preventDefault();
        const now = Date.now();
        if (now - lastZoomAt < 150) return;
        lastZoomAt = now;
        mdv.zoomStep(e.deltaY < 0 ? 1 : -1);
      },
      { passive: false },
    );
  }

  return { mdv, emit };
}

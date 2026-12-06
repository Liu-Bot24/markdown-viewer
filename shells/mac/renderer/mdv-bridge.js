// WKWebView bridge for macOS: exposes window.mdv matching the desktop interface.
import { isMarkdownPath, resolveHref, setPathHooks, yearMarks } from '../../../packages/core/src/shared/paths.js';
import { naturalCompare } from '../../../packages/core/src/ui/util.js';

const LIST_PAGE = 2000;

function encPath(p) {
  return String(p)
    .split('/')
    .map((seg) => encodeURIComponent(seg))
    .join('/');
}

function native(ch, ...args) {
  const safeArgs = JSON.parse(JSON.stringify(args ?? []));
  return window.webkit.messageHandlers.mdv.postMessage({ ch, args: safeArgs });
}

export function installBridge() {
  const listeners = {
    'open-targets': new Set(),
    menu: new Set(),
    'file-changed': new Set(),
  };

  function emit(ch, payload) {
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

  window.__mdvEmit = emit;

  function on(ch, handler) {
    const set = listeners[ch];
    set.add(handler);
    return () => set.delete(handler);
  }

  // Same-origin relative URLs (/@file/...) pass DOMPurify's URI regexp and avoid CORS issues.
  setPathHooks({
    resourceUrl: (p) => {
      if (typeof p !== 'string' || !p.startsWith('/') || p.startsWith('//')) return null;
      return '/@file' + encPath(p);
    },
    resourcePath: (url) => {
      if (!url) return null;
      try {
        const u = new URL(url, location.href);
        if (u.protocol !== location.protocol || u.host !== location.host) return null;
        if (!u.pathname.startsWith('/@file/')) return null;
        const rest = u.pathname.slice('/@file'.length);
        return rest
          .split('/')
          .map((seg) => decodeURIComponent(seg))
          .join('/');
      } catch {
        return null;
      }
    },
  });

  // Cache sorted directory listings for paginated folder views.
  const listCache = new Map();
  function cacheSet(key, val) {
    if (listCache.has(key)) listCache.delete(key);
    listCache.set(key, val);
    if (listCache.size > 10) listCache.delete(listCache.keys().next().value);
  }

  window.mdv = {
    caps: { edition: 'desktop', platform: 'mac' },

    getState: () => native('state:get'),
    patchState: (partial) => native('state:patch', partial),
    addRecent: (p) => native('recent:add', p),
    removeRecent: (p) => native('recent:remove', p),
    ready: () => native('renderer:ready'),

    async readFile(p) {
      let res;
      try {
        res = await fetch('/@read' + encPath(p), { cache: 'no-store' });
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
        const base = dir.endsWith('/') ? dir : dir + '/';
        const out = [];
        for (const e of r.entries || []) {
          const isDir = !!e.isDir;
          const isMd = !isDir && isMarkdownPath(e.name);
          if (!isDir && !isMd && !opts.all) continue;
          const item = { name: e.name, path: base + e.name, isDir, isMd };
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
    editNative: (cmd) => native('edit:native', cmd),
    zoomStep: (dir) => native('zoom:step', dir),
    getZoom: () => native('zoom:get'),
    // Drag-and-drop is handled natively by the WKWebView subclass.
    pathForFile: () => '',

    onOpenTargets: (h) => on('open-targets', h),
    onMenu: (h) => on('menu', h),
    onFileChanged: (h) => on('file-changed', h),
  };

  // Ctrl+Tab / Ctrl+Shift+Tab switches tabs.
  document.addEventListener('keydown', (e) => {
    if (e.ctrlKey && !e.metaKey && !e.altKey && e.key === 'Tab') {
      e.preventDefault();
      emit('menu', { cmd: e.shiftKey ? 'prev-tab' : 'next-tab' });
    }
  });

  // Cmd/Ctrl + wheel zooms, throttled to ~150ms.
  let lastZoomAt = 0;
  window.addEventListener(
    'wheel',
    (e) => {
      if (!(e.metaKey || e.ctrlKey) || e.deltaY === 0) return;
      e.preventDefault();
      const now = Date.now();
      if (now - lastZoomAt < 150) return;
      lastZoomAt = now;
      window.mdv.zoomStep(e.deltaY < 0 ? 1 : -1);
    },
    { passive: false },
  );
}

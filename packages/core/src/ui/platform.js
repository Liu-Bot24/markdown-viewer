// Platform-specific UI labels, modifier keys and shortcut formatting.
// Each shell declares window.mdv.caps.platform: 'win' | 'mac' | 'web'.
import { caps } from './util.js';

/** Current shell platform ('win' | 'mac' | 'web'). */
export function platform() {
  return caps().platform || 'win';
}

export function isMac() {
  return platform() === 'mac';
}

/**
 * Primary modifier key for clicks and shortcuts (Cmd on macOS desktop,
 * Ctrl on Windows, Ctrl or Cmd on web where the browser OS varies).
 */
export function isMod(e) {
  if (!e) return false;
  const p = platform();
  if (p === 'mac') return Boolean(e.metaKey);
  if (p === 'web') return Boolean(e.ctrlKey || e.metaKey);
  return Boolean(e.ctrlKey);
}

/** OS file manager display name. */
export function fileManagerName() {
  return isMac() ? '访达' : '资源管理器';
}

/** "在资源管理器中显示" / "在访达中显示" (or verb="打开", "显示目标"). */
export function revealLabel(verb = '显示') {
  return `在${fileManagerName()}中${verb}`;
}

const MAC_SPECIAL = {
  'Alt+←': '⌘[',
  'Alt+→': '⌘]',
};

/**
 * Format a canonical Windows-style shortcut (e.g. "Ctrl+Shift+O") for the
 * active platform. Returns the input unchanged on Windows/web.
 */
export function shortcut(spec) {
  if (!isMac() || !spec) return spec;
  if (MAC_SPECIAL[spec]) return MAC_SPECIAL[spec];
  const parts = String(spec).split('+');
  if (parts.length < 2) return spec;
  const key = parts.pop();
  const mods = new Set(parts.map((m) => m.toLowerCase()));
  let out = '';
  if (mods.has('shift')) out += '⇧';
  if (mods.has('alt') || mods.has('option')) out += '⌥';
  if (mods.has('ctrl') || mods.has('cmd') || mods.has('meta')) out += '⌘';
  return out + key;
}

const SHORTCUT_RE = /\b(?:Ctrl(?:\+Shift|\+Alt)?\+[A-Za-z0-9]|Alt\+[←→])/g;

/**
 * Stamp `data-platform` on <html> (for platform CSS fonts) and rewrite static
 * Windows-style shortcut hints in element titles when running on macOS.
 */
export function applyPlatformUI(root = document) {
  const p = platform();
  if (root && root.documentElement) {
    root.documentElement.dataset.platform = p;
  }
  if (!isMac() || !root || !root.querySelectorAll) return;
  for (const el of root.querySelectorAll('[title]')) {
    const t = el.getAttribute('title');
    if (t && SHORTCUT_RE.test(t)) {
      SHORTCUT_RE.lastIndex = 0;
      el.setAttribute('title', t.replace(SHORTCUT_RE, (m) => shortcut(m)));
    }
  }
}

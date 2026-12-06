// Bidirectional encoding between native file paths (Windows drive, UNC, POSIX)
// and same-origin /@file or /@read URLs.

const DRIVE_RE = /^[a-zA-Z]:$/;

function encSeg(seg) {
  return encodeURIComponent(seg);
}

function safeDec(seg) {
  try {
    return decodeURIComponent(seg);
  } catch {
    return null;
  }
}

/**
 * Encode a native local path into a route path under `prefix` (e.g. '/@file' or '/@read').
 * Returns null for non-absolute or invalid paths.
 */
export function encodeLocalRoute(prefix, nativePath) {
  if (typeof nativePath !== 'string' || !nativePath) return null;
  const norm = nativePath.replace(/\\/g, '/');

  // UNC path: \\host\share\... or //host/share/...
  if (norm.startsWith('//')) {
    const rest = norm.slice(2).split('/').filter((s, i) => i < 2 || s.length > 0);
    if (rest.length < 2 || !rest[0] || !rest[1]) return null;
    if (rest.includes('..')) return null;
    return `${prefix}/@unc/${rest.map(encSeg).join('/')}`;
  }

  // Windows drive path: D:\a\b or D:/a/b
  if (/^[a-zA-Z]:\//.test(norm) || DRIVE_RE.test(norm)) {
    const parts = norm.split('/');
    const drive = parts.shift();
    // Preserve trailing empty segment only if root "D:/" -> ["D:", ""]
    const segs = parts.filter((s) => s.length > 0);
    if (segs.includes('..')) return null;
    return segs.length ? `${prefix}/${encSeg(drive)}/${segs.map(encSeg).join('/')}` : `${prefix}/${encSeg(drive)}`;
  }

  // POSIX absolute path: /Users/a/b
  if (norm.startsWith('/')) {
    const segs = norm.slice(1).split('/');
    if (segs.includes('..')) return null;
    return `${prefix}/${segs.map(encSeg).join('/')}`;
  }

  return null;
}

/**
 * Decode a `/@file/...` or `/@read/...` route pathname back to a native path.
 * Rejects any segment equal to `..` or malformed percent-encoding.
 */
export function decodeLocalRoute(prefix, pathname) {
  const lead = prefix + '/';
  if (typeof pathname !== 'string' || !pathname.startsWith(lead)) return null;
  const rawSegs = pathname.slice(lead.length).split('/');
  const segs = [];
  for (const raw of rawSegs) {
    const d = safeDec(raw);
    if (d === null || d === '..') return null;
    segs.push(d);
  }
  if (!segs.length) return null;

  if (segs[0] === '@unc') {
    if (segs.length < 3 || !segs[1] || !segs[2]) return null;
    return '\\\\' + segs.slice(1).join('\\');
  }
  if (DRIVE_RE.test(segs[0])) {
    return segs.length === 1 ? segs[0] + '\\' : segs.join('\\');
  }
  return '/' + segs.join('/');
}

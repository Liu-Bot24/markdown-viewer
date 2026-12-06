// Build the native Windows Tauri 2 release binary and create the portable zip in release/.
// Also compiles the Inno Setup installer when ISCC.exe is installed.
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';

const winDir = path.resolve(import.meta.dirname, '..');
const root = path.resolve(winDir, '..', '..');
const pkg = JSON.parse(fs.readFileSync(path.join(root, 'package.json'), 'utf8'));
const tauriDir = path.join(winDir, 'src-tauri');
const exePath = path.join(tauriDir, 'target', 'release', 'mdview.exe');
const releaseDir = path.join(root, 'release');

console.log('==> Building Windows renderer (release, no sourcemaps)...');
execFileSync(process.execPath, [path.join(winDir, 'scripts', 'build-renderer.mjs')], {
  cwd: root,
  stdio: 'inherit',
});

console.log('==> Building Rust release binary...');
execFileSync('cargo', ['build', '--release'], {
  cwd: tauriDir,
  stdio: 'inherit',
});

const stat = fs.statSync(exePath);
console.log(`==> Built ${path.relative(root, exePath)} (${(stat.size / 1024 / 1024).toFixed(2)} MiB)`);

// Portable zip: MD Viewer/mdview.exe
fs.mkdirSync(releaseDir, { recursive: true });
const stageDir = path.join(root, 'out', 'mdview-win-native');
fs.rmSync(stageDir, { recursive: true, force: true });
const appDir = path.join(stageDir, 'MD Viewer');
fs.mkdirSync(appDir, { recursive: true });
fs.copyFileSync(exePath, path.join(appDir, 'mdview.exe'));

const zipPath = path.join(releaseDir, `MDViewer-${pkg.version}-Native-Portable.zip`);
fs.rmSync(zipPath, { force: true });
execFileSync(
  'pwsh',
  [
    '-NoProfile',
    '-Command',
    `Compress-Archive -Path '${appDir}' -DestinationPath '${zipPath}' -CompressionLevel Optimal`,
  ],
  { stdio: 'inherit' },
);
const zipStat = fs.statSync(zipPath);
console.log(`==> Portable zip: ${path.relative(root, zipPath)} (${(zipStat.size / 1024 / 1024).toFixed(2)} MiB)`);

// Optional Inno Setup build if ISCC is available
const isccCandidates = [
  'C:\\Program Files (x86)\\Inno Setup 6\\ISCC.exe',
  'C:\\Program Files\\Inno Setup 6\\ISCC.exe',
];
const iscc = isccCandidates.find((p) => fs.existsSync(p));
if (iscc) {
  console.log('==> Building Inno Setup installer...');
  execFileSync(iscc, [`/DAppVersion=${pkg.version}`, path.join(root, 'install', 'mdview-tauri.iss')], {
    cwd: root,
    stdio: 'inherit',
  });
} else {
  console.log('==> ISCC.exe not found; skipped Setup.exe (install Inno Setup 6 and run install/mdview-tauri.iss).');
}

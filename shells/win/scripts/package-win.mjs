// Build the Windows app (renderer + Tauri release binary) and stage it as out/mdview-win-x64/mdview.exe,
// the folder install/mdview-setup.ps1, install/mdview.iss and scripts/release.ps1 take it from.
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';

const winDir = path.resolve(import.meta.dirname, '..');
const root = path.resolve(winDir, '..', '..');
const tauriDir = path.join(winDir, 'src-tauri');
const exePath = path.join(tauriDir, 'target', 'release', 'mdview.exe');
const stageDir = path.join(root, 'out', 'mdview-win-x64');

execFileSync(process.execPath, [path.join(winDir, 'scripts', 'build-renderer.mjs')], { cwd: root, stdio: 'inherit' });
execFileSync('cargo', ['build', '--release'], { cwd: tauriDir, stdio: 'inherit' });

fs.rmSync(stageDir, { recursive: true, force: true });
fs.mkdirSync(stageDir, { recursive: true });
fs.copyFileSync(exePath, path.join(stageDir, 'mdview.exe'));
const mb = (fs.statSync(exePath).size / 1024 / 1024).toFixed(2);
console.log(`packaged ${path.relative(root, path.join(stageDir, 'mdview.exe'))} (${mb} MiB)`);

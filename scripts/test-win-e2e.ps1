# Run the complete E2E suite against the Windows Tauri 2 shell (requires selftest feature build).
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$root = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
Push-Location $root
try {
  npm run build:win-renderer
  Push-Location (Join-Path $root 'shells\win\src-tauri')
  try {
    cargo test
    cargo build --features selftest
  } finally {
    Pop-Location
  }

  $exe = Join-Path $root 'shells\win\src-tauri\target\debug\mdview.exe'
  & $exe --selftest test\selftest\spec.json
  if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
  & $exe --selftest test\selftest\outline.json
  if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
  node scripts\make-edit-spec.mjs
  & $exe --selftest test\selftest\edit.json
  if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
  node scripts\make-lightbox-spec.mjs
  & $exe --selftest test\selftest\lightbox.json
  if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
  node scripts\make-folder-spec.mjs
  & $exe --selftest test\selftest\folder.json
  if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
  & $exe --selftest test\selftest\pdf.json
  if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
  node scripts\cli-e2e.mjs $exe
  if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
} finally {
  Pop-Location
}

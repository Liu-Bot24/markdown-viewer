<#
.SYNOPSIS
Measure startup latency and process-tree memory for MD Viewer (Electron or Tauri).

.EXAMPLE
pwsh -File scripts/measure.ps1 -Exe out\mdview-win32-x64\mdview.exe
pwsh -File scripts/measure.ps1 -Exe out\mdview-win32-x64\mdview.exe -Target test\fixtures\large\big-generic.md -SettleSec 5
#>
param(
  [Parameter(Mandatory = $true)]
  [string]$Exe,
  [string]$Target = '',
  [int]$SettleSec = 4,
  [int]$TimeoutSec = 20,
  [switch]$Json
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$exePath = (Resolve-Path $Exe).Path
$targetPath = if ($Target) { (Resolve-Path $Target).Path } else { '' }
$tmpUserData = Join-Path ([IO.Path]::GetTempPath()) ("mdview-measure-" + [guid]::NewGuid().ToString('N').Substring(0, 8))
New-Item -ItemType Directory -Path $tmpUserData -Force | Out-Null

function Get-ProcessTreeIds([int]$RootPid) {
  $all = Get-CimInstance Win32_Process | Select-Object ProcessId, ParentProcessId, Name
  $byParent = @{}
  foreach ($p in $all) {
    $ppid = [int]$p.ParentProcessId
    if (-not $byParent.ContainsKey($ppid)) { $byParent[$ppid] = [System.Collections.Generic.List[int]]::new() }
    $byParent[$ppid].Add([int]$p.ProcessId)
  }
  $visited = [System.Collections.Generic.HashSet[int]]::new()
  $queue = [System.Collections.Generic.Queue[int]]::new()
  $queue.Enqueue($RootPid)
  [void]$visited.Add($RootPid)
  while ($queue.Count -gt 0) {
    $cur = $queue.Dequeue()
    if ($byParent.ContainsKey($cur)) {
      foreach ($child in $byParent[$cur]) {
        if ($visited.Add($child)) { $queue.Enqueue($child) }
      }
    }
  }
  return @($visited)
}

Add-Type @"
using System;
using System.Runtime.InteropServices;
public static class MdvWin32 {
  [DllImport("user32.dll")]
  public static extern bool IsWindowVisible(IntPtr hWnd);
}
"@

$prevUserData = $env:MDV_USER_DATA
$proc = $null
try {
  $env:MDV_USER_DATA = $tmpUserData
  $psi = [System.Diagnostics.ProcessStartInfo]::new()
  $psi.FileName = $exePath
  $psi.UseShellExecute = $false
  if ($targetPath) {
    $psi.ArgumentList.Add($targetPath)
  }

  $sw = [System.Diagnostics.Stopwatch]::StartNew()
  $proc = [System.Diagnostics.Process]::Start($psi)

  $windowShownMs = $null
  $deadline = $TimeoutSec * 1000
  while ($sw.ElapsedMilliseconds -lt $deadline) {
    if ($proc.HasExited) { break }
    $proc.Refresh()
    $hwnd = $proc.MainWindowHandle
    if ($hwnd -ne [IntPtr]::Zero -and [MdvWin32]::IsWindowVisible($hwnd)) {
      $windowShownMs = $sw.ElapsedMilliseconds
      break
    }
    Start-Sleep -Milliseconds 15
  }

  if ($proc.HasExited) {
    throw "Process exited early with code $($proc.ExitCode)"
  }

  Start-Sleep -Seconds $SettleSec

  $pids = Get-ProcessTreeIds -RootPid $proc.Id
  $perfRows = Get-CimInstance Win32_PerfFormattedData_PerfProc_Process |
    Where-Object { $pids -contains [int]$_.IDProcess }

  $perfMap = @{}
  foreach ($row in $perfRows) {
    $perfMap[[int]$row.IDProcess] = [int64]$row.WorkingSetPrivate
  }

  $procs = @()
  $totalPrivateWs = [int64]0
  $totalWs = [int64]0
  $totalCommit = [int64]0

  foreach ($id in $pids) {
    $gp = Get-Process -Id $id -ErrorAction SilentlyContinue
    if (-not $gp) { continue }
    $pws = if ($perfMap.ContainsKey($id)) { $perfMap[$id] } else { [int64]$gp.WorkingSet64 }
    $totalPrivateWs += $pws
    $totalWs += [int64]$gp.WorkingSet64
    $totalCommit += [int64]$gp.PrivateMemorySize64
    $procs += [pscustomobject]@{
      pid = $id
      name = $gp.ProcessName
      privateWorkingSetMB = [math]::Round($pws / 1MB, 2)
      workingSetMB = [math]::Round($gp.WorkingSet64 / 1MB, 2)
      commitMB = [math]::Round($gp.PrivateMemorySize64 / 1MB, 2)
    }
  }

  $result = [pscustomobject]@{
    exe = $exePath
    target = if ($targetPath) { $targetPath } else { '(welcome)' }
    settleSec = $SettleSec
    windowShownMs = $windowShownMs
    processCount = $procs.Count
    totalPrivateWorkingSetMB = [math]::Round($totalPrivateWs / 1MB, 2)
    totalWorkingSetMB = [math]::Round($totalWs / 1MB, 2)
    totalCommitMB = [math]::Round($totalCommit / 1MB, 2)
    processes = $procs
  }

  if ($Json) {
    $result | ConvertTo-Json -Depth 4
  } else {
    Write-Host "Target: $($result.target)"
    Write-Host ("  Window shown: {0} ms" -f $result.windowShownMs)
    Write-Host ("  Processes:    {0}" -f $result.processCount)
    Write-Host ("  Private WS:   {0} MB  (Task Manager memory)" -f $result.totalPrivateWorkingSetMB)
    Write-Host ("  Working Set:  {0} MB" -f $result.totalWorkingSetMB)
    Write-Host ("  Commit:       {0} MB" -f $result.totalCommitMB)
    foreach ($p in ($procs | Sort-Object -Property privateWorkingSetMB -Descending)) {
      Write-Host ("    - {0} (PID {1}): PrivateWS={2} MB, Commit={3} MB" -f $p.name, $p.pid, $p.privateWorkingSetMB, $p.commitMB)
    }
  }
} finally {
  if ($null -eq $prevUserData) {
    Remove-Item Env:MDV_USER_DATA -ErrorAction SilentlyContinue
  } else {
    $env:MDV_USER_DATA = $prevUserData
  }
  if ($proc -and -not $proc.HasExited) {
    $toKill = Get-ProcessTreeIds -RootPid $proc.Id
    foreach ($id in $toKill) {
      Stop-Process -Id $id -Force -ErrorAction SilentlyContinue
    }
    $proc.WaitForExit(3000) | Out-Null
  }
  Remove-Item -LiteralPath $tmpUserData -Recurse -Force -ErrorAction SilentlyContinue
}

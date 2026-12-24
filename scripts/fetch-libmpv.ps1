# Fetches libmpv-2.dll (mpv dev build) for local dev / CI on Windows.
# Output: src-tauri\libmpv\libmpv-2.dll  (+ copied into target\debug if the dev exe exists)
#
# Source: the SourceForge archive of shinchiro/mpv-winbuild-cmake. Its GitHub
# releases hold the same files, but are deleted after about two months.
# The archive is .7z, so we also fetch 7zr.exe (7-Zip standalone, extract-only)
# into %TEMP% once.
$ErrorActionPreference = "Stop"

$Root = Split-Path -Parent $PSScriptRoot
$DestDir = Join-Path $Root "src-tauri\libmpv"
New-Item -ItemType Directory -Force -Path $DestDir | Out-Null

# Pin the mpv dev build (tag = release date, commit = mpv git hash).
$Tag = "20260927"
$Commit = "a1bf4b6559"
$Sha256 = "3a80c48d271a8aa77f7b6617cd7f182a87370361cd23635562927c9eac74ac5c"
$ArcName = "mpv-dev-x86_64-$Tag-git-$Commit.7z"
$ArcUrl = "https://downloads.sourceforge.net/project/mpv-player-windows/libmpv/$ArcName"
$Arc = Join-Path $env:TEMP $ArcName

# --- download the archive ---
if (-not (Test-Path $Arc) -or (Get-FileHash $Arc).Hash -ne $Sha256) {
  Remove-Item $Arc -ErrorAction SilentlyContinue
  & curl.exe -f -L -sS --retry 3 --max-time 600 -o $Arc $ArcUrl
  if ($LASTEXITCODE -ne 0) { throw "download failed: $ArcUrl" }
  $Got = (Get-FileHash $Arc).Hash
  if ($Got -ne $Sha256) { throw "not the pinned file: $ArcUrl has SHA-256 $Got" }
}

# --- ensure an extractor (7-Zip standalone handles .7z) ---
$7zr = Join-Path $env:TEMP "7zr.exe"
if (-not (Test-Path $7zr)) {
  & curl.exe -L -sS --max-time 120 -o $7zr "https://www.7-zip.org/a/7zr.exe"
  if (-not (Test-Path $7zr)) { throw "could not download 7zr.exe" }
}

# --- extract ---
$Out = Join-Path $env:TEMP ("mpv-dev-x-" + $Commit)
Remove-Item -Recurse -Force $Out -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force -Path $Out | Out-Null
& $7zr x $Arc "-o$Out" -y | Out-Null

$Dll = Get-ChildItem -Recurse -Path $Out -Filter *.dll |
  Where-Object { $_.Name -match 'mpv' } | Select-Object -First 1
if (-not $Dll) { throw "no libmpv dll inside the archive" }
Copy-Item $Dll.FullName (Join-Path $DestDir "libmpv-2.dll") -Force

# --- also drop it next to the dev exe when a debug build exists ---
$DebugDir = Join-Path $Root "target\debug"
if (Test-Path (Join-Path $DebugDir "iwaks.exe")) {
  Copy-Item $Dll.FullName (Join-Path $DebugDir "libmpv-2.dll") -Force
  Write-Host "copied libmpv-2.dll to target\debug"
}

$Size = (Get-Item (Join-Path $DestDir "libmpv-2.dll")).Length
Write-Host ("libmpv-2.dll ready: {0} bytes" -f $Size)
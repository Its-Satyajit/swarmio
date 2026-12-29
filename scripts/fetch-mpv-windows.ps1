# Provision libmpv for a native Windows (MSVC) build.
#
# Downloads the latest Windows libmpv build (shinchiro/mpv-winbuild-cmake),
# extracts libmpv-2.dll and the headers into target/mpv, and generates the
# MSVC import library mpv.lib from the DLL's exports (the upstream archive only
# ships a MinGW libmpv.dll.a, which the MSVC linker cannot use for `-lmpv`).
# build.rs picks up target/mpv automatically; override with MPV_LIBS.
#
# Usage:
#   powershell -ExecutionPolicy Bypass -File scripts/fetch-mpv-windows.ps1
#   ... -Archive C:\downloads\mpv-dev-x86_64-*.7z   # offline / pinned archive
#   ... -Dumpbin <path> -Lib <path>                 # explicit VS tools
param(
    [string]$Archive = "",
    [string]$Dest = "",
    [string]$Dumpbin = "",
    [string]$Lib = "",
    [switch]$Force
)

$ErrorActionPreference = "Stop"
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12

Set-Location (Join-Path $PSScriptRoot "..")

# Both architectures the app ships for: the archive name and the /MACHINE
# value for the import library follow the running Windows.
$hostArch = if ($env:PROCESSOR_ARCHITEW6432) { $env:PROCESSOR_ARCHITEW6432 } else { $env:PROCESSOR_ARCHITECTURE }
switch ($hostArch.ToUpperInvariant()) {
    "AMD64" { $assetPattern = '^mpv-dev-x86_64-\d+.*\.7z$'; $machine = "X64" }
    "ARM64" { $assetPattern = '^mpv-dev-aarch64-\d+.*\.7z$'; $machine = "ARM64" }
    default { throw "unsupported Windows architecture: $hostArch (supported: x86_64, arm64)" }
}
if (-not $Dest) { $Dest = Join-Path "target" "mpv" }
New-Item -ItemType Directory -Force -Path $Dest | Out-Null

$dll = Join-Path $Dest "libmpv-2.dll"
$implib = Join-Path $Dest "mpv.lib"
if (-not $Force -and (Test-Path $dll) -and (Test-Path $implib)) {
    Write-Host "libmpv already present in $Dest (use -Force to refresh)"
    exit 0
}

function Find-VsTool([string]$Name, [string]$Explicit) {
    if ($Explicit) {
        if (Test-Path $Explicit) { return (Resolve-Path $Explicit).Path }
        throw "$Name not found at $Explicit"
    }
    $onPath = Get-Command $Name -ErrorAction SilentlyContinue
    if ($onPath) { return $onPath.Source }
    $vswhere = Join-Path ${env:ProgramFiles(x86)} "Microsoft Visual Studio\Installer\vswhere.exe"
    if (Test-Path $vswhere) {
        $vsPath = & $vswhere -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
        if (-not $vsPath) { $vsPath = & $vswhere -latest -products * -property installationPath }
        if ($vsPath) {
            $msvc = Join-Path $vsPath "VC\Tools\MSVC"
            if (Test-Path $msvc) {
                $version = Get-ChildItem $msvc -Directory | Sort-Object Name -Descending | Select-Object -First 1
                foreach ($hostDir in @("Hostx64\x64", "Hostx64\arm64", "Hostarm64\arm64", "Hostarm64\x64", "Hostx86\x64")) {
                    $candidate = Join-Path $version.FullName "bin\$hostDir\$Name"
                    if (Test-Path $candidate) { return $candidate }
                }
            }
        }
    }
    throw "$Name not found. Install Visual Studio Build Tools with the C++ workload (or the Rust MSVC prerequisites), or pass -Dumpbin/-Lib."
}

$dumpbin = Find-VsTool "dumpbin.exe" $Dumpbin
$libTool = Find-VsTool "lib.exe" $Lib

if (-not $Archive) {
    Write-Host "Fetching the latest mpv-dev Windows archive..."
    $headers = @{ "User-Agent" = "swarmio-fetch-mpv" }
    if ($env:GITHUB_TOKEN) { $headers["Authorization"] = "Bearer $env:GITHUB_TOKEN" }
    $release = Invoke-RestMethod -UseBasicParsing -Headers $headers -Uri "https://api.github.com/repos/shinchiro/mpv-winbuild-cmake/releases/latest"
    # Plain x86_64 (not -v3) so the package runs on any 64-bit Windows CPU;
    # arm64 has a single build.
    $asset = $release.assets | Where-Object { $_.name -match $assetPattern } | Select-Object -First 1
    if (-not $asset) { throw "no $assetPattern archive in the latest release" }
    $Archive = Join-Path $Dest $asset.name
    if (-not (Test-Path $Archive)) {
        Invoke-WebRequest -UseBasicParsing -Headers $headers -Uri $asset.browser_download_url -OutFile $Archive
    }
    Write-Host "Downloaded $($asset.name)"
}
if (-not (Test-Path $Archive)) { throw "archive not found: $Archive" }

# 7-Zip when installed, otherwise the bsdtar that ships with Windows 10+.
$sevenZip = @(
    (Join-Path $env:ProgramFiles "7-Zip\7z.exe"),
    (Join-Path ${env:ProgramFiles(x86)} "7-Zip\7z.exe")
) | Where-Object { Test-Path $_ } | Select-Object -First 1
if ($sevenZip) {
    & $sevenZip x -y "-o$Dest" $Archive "libmpv-2.dll" "include\mpv\*.h" | Out-Null
} else {
    $tar = Join-Path $env:SystemRoot "System32\tar.exe"
    if (-not (Test-Path $tar)) { throw "neither 7-Zip nor Windows tar.exe was found to extract $Archive" }
    & $tar -xf $Archive -C $Dest "libmpv-2.dll" "include/mpv"
}
if ($LASTEXITCODE -ne 0) { throw "failed to extract $Archive" }
if (-not (Test-Path $dll)) { throw "extracted archive does not contain libmpv-2.dll" }

# Build an MSVC import library from the DLL exports.
$exportsFile = Join-Path $Dest "exports.txt"
& $dumpbin /EXPORTS $dll | Out-File -Encoding utf8 $exportsFile
if ($LASTEXITCODE -ne 0) { throw "dumpbin /EXPORTS failed" }
# libmpv's client API is the mpv_* symbols; the DLL also exports symbols of
# its statically linked dependencies (opus, sixel, Java bindings) that the
# import library does not need.
$names = @()
foreach ($line in Get-Content $exportsFile) {
    if ($line -match '^\s+\d+\s+[0-9A-Fa-f]+\s+[0-9A-Fa-f]{8}\s+(mpv_\S+)\s*$') {
        $names += $Matches[1]
    }
}
if ($names.Count -eq 0) { throw "no mpv_* exports found in libmpv-2.dll" }
$def = Join-Path $Dest "mpv.def"
$lines = @("LIBRARY libmpv-2.dll", "EXPORTS") + ($names | ForEach-Object { "    $_" })
Set-Content -Path $def -Value $lines -Encoding ASCII

& $libTool "/DEF:$def" "/OUT:$implib" "/MACHINE:$machine" "/NOLOGO"
if ($LASTEXITCODE -ne 0 -or -not (Test-Path $implib)) { throw "lib.exe failed to create mpv.lib" }

$sizeMb = [math]::Round((Get-Item $dll).Length / 1MB, 1)
Write-Host "libmpv ready in $Dest ($($names.Count) mpv_* exports, libmpv-2.dll ${sizeMb} MiB)"
Write-Host "  mpv.lib      -> linked by build.rs (mpv.lib must stay next to the build)"
Write-Host "  libmpv-2.dll -> copy next to swarmio.exe (package-windows.ps1 does this)"

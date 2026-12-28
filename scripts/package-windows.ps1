$ErrorActionPreference = 'Stop'
function Get-VeylDigest([string]$FilePath) {
    $stream = [IO.File]::OpenRead($FilePath)
    $hash = [Security.Cryptography.SHA256]::Create()
    try { return [BitConverter]::ToString($hash.ComputeHash($stream)).Replace('-', '') }
    finally { $stream.Dispose(); $hash.Dispose() }
}
$root = Split-Path -Parent $PSScriptRoot
$binary = Get-Item -LiteralPath (Join-Path $root 'src-tauri\target\x86_64-pc-windows-msvc\release\veyl.exe')
$version = $binary.VersionInfo.ProductVersion
if ($version -notmatch '^\d+\.\d+\.\d+$') { throw 'Unexpected Veyl version' }

$out = New-Item -ItemType Directory -Force -Path (Join-Path $root 'release')
$exe = Join-Path $out.FullName 'Veyl.exe'
$license = Join-Path $out.FullName 'LICENSE.txt'
$zip = Join-Path $out.FullName "Veyl-$version-windows-x64.zip"
$spec = Get-Content -Raw -LiteralPath (Join-Path $root 'src-tauri\bundled-xray.json') | ConvertFrom-Json
$cache = (New-Item -ItemType Directory -Force -Path (Join-Path $root 'src-tauri\target\bundle-cache')).FullName
$source = Join-Path $cache 'Xray-windows-64.zip'
if ($spec.core -notmatch '^v[0-9.]+$') { throw 'Invalid core version' }
if (!(Test-Path -LiteralPath $source) -or (Get-VeylDigest $source) -ne $spec.archive) {
    $url = "https://github.com/XTLS/Xray-core/releases/download/$($spec.core)/Xray-windows-64.zip"
    Invoke-WebRequest -UseBasicParsing -Uri $url -OutFile $source -TimeoutSec 180
}
if ((Get-VeylDigest $source) -ne $spec.archive) { throw 'Xray archive hash mismatch' }
Add-Type -AssemblyName System.IO.Compression, System.IO.Compression.FileSystem
# A fresh staging directory ensures local settings, browser caches and profiles
# can never enter a release. Do not copy data back over an existing installation.
$stage = Join-Path $cache ([guid]::NewGuid().ToString('N'))
$data = Join-Path $stage 'data'
$core = (New-Item -ItemType Directory -Path (Join-Path $data 'xray') -Force).FullName
$temp = Join-Path $out.FullName ([guid]::NewGuid().ToString('N') + '.zip')
try {
    $archive = [IO.Compression.ZipFile]::OpenRead($source)
    try {
        foreach ($name in 'xray.exe','wintun.dll','geoip.dat','geosite.dat','LICENSE','LICENSE-Wintun') {
            $entry = $archive.GetEntry($name)
            if (!$entry) { throw "Missing $name" }
            $file = Join-Path $core $name
            [IO.Compression.ZipFileExtensions]::ExtractToFile($entry, $file)
            if ((Get-VeylDigest $file) -ne $spec.files.$name) { throw "Invalid $name" }
        }
    } finally { $archive.Dispose() }
    [void](New-Item -ItemType Directory -Path (Join-Path $data 'webview'))
    [IO.File]::WriteAllText((Join-Path $data 'settings.json'), '{"selected":"","tun":false,"automatic":true,"language":"system","killSwitch":false,"logLevel":"warning"}')
    [IO.File]::WriteAllBytes((Join-Path $data 'profiles.bin'), [byte[]]@())
    Copy-Item -LiteralPath $binary.FullName -Destination (Join-Path $stage 'Veyl.exe')
    Copy-Item -LiteralPath (Join-Path $root 'LICENSE') -Destination (Join-Path $stage 'LICENSE.txt')
    $notice = [IO.File]::ReadAllText((Join-Path $root 'node_modules\flag-icons\LICENSE'))
    [IO.File]::AppendAllText((Join-Path $stage 'LICENSE.txt'), [Environment]::NewLine + 'flag-icons' + [Environment]::NewLine + $notice)
    # Explicit separators and the empty webview directory work with Explorer and 7-Zip.
    $archive = [IO.Compression.ZipFile]::Open($temp, [IO.Compression.ZipArchiveMode]::Create)
    try {
        [void]$archive.CreateEntry('data/webview/')
        foreach ($file in Get-ChildItem -LiteralPath $stage -Recurse -File) {
            $name = $file.FullName.Substring($stage.Length + 1).Replace('\','/')
            [void][IO.Compression.ZipFileExtensions]::CreateEntryFromFile($archive, $file.FullName, $name)
        }
    } finally { $archive.Dispose() }
    if ([IO.File]::Exists($zip)) {
        [IO.File]::Replace($temp, $zip, [NullString]::Value)
    } else {
        [IO.File]::Move($temp, $zip)
    }
    Copy-Item -LiteralPath (Join-Path $stage 'Veyl.exe') -Destination $exe -Force
    Copy-Item -LiteralPath (Join-Path $stage 'LICENSE.txt') -Destination $license -Force
    $local = Join-Path $out.FullName 'data'
    if (!(Test-Path -LiteralPath $local)) { [IO.Directory]::Move($data, $local) }
} finally {
    if (Test-Path -LiteralPath $temp) { Remove-Item -LiteralPath $temp }
    $resolved = (Resolve-Path -LiteralPath $stage).Path
    if ((Split-Path -Parent $resolved) -eq $cache -and (Split-Path -Leaf $resolved) -match '^[a-f0-9]{32}$') {
        Remove-Item -LiteralPath $resolved -Recurse -Force
    }
}
Write-Output $exe,$zip

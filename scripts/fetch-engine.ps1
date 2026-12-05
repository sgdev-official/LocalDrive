param(
    [string]$Destination
)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'

$version = 'v1.76.0-extra'
$sha256 = 'A9BB4C6F30E7C6F73ABA05D9EA3355C0C540E7ADD2E10480A7C976516DCD2D37'
$url = "https://github.com/gulp79/rclone-extra/releases/download/$version/rclone-windows-amd64.zip"

# Hosted runners have shipped Windows PowerShell builds without Get-FileHash,
# so hash and unzip through .NET instead of cmdlets.
function Get-Sha256([string]$Path) {
    $sha = [System.Security.Cryptography.SHA256]::Create()
    $stream = [System.IO.File]::OpenRead($Path)
    try {
        $bytes = $sha.ComputeHash($stream)
    }
    finally {
        $stream.Dispose()
        $sha.Dispose()
    }
    return (($bytes | ForEach-Object { $_.ToString('x2') }) -join '')
}

if (-not $Destination) {
    $Destination = Join-Path $PSScriptRoot '..\src-tauri\binaries'
}
$Destination = [IO.Path]::GetFullPath($Destination)
New-Item -ItemType Directory -Force -Path $Destination | Out-Null

$target = Join-Path $Destination 'rclone-x86_64-pc-windows-msvc.exe'
if (Test-Path -LiteralPath $target) {
    Write-Host "Engine already present: $target"
    exit 0
}

$temp = Join-Path ([IO.Path]::GetTempPath()) ('localdrive-engine-' + [Guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Force -Path $temp | Out-Null

try {
    $archive = Join-Path $temp 'rclone.zip'
    Write-Host "Downloading rclone-extra $version ..."
    Invoke-WebRequest -Uri $url -OutFile $archive

    $actual = Get-Sha256 $archive
    if ($actual -ne $sha256.ToLower()) {
        throw "Engine checksum mismatch. Expected $sha256, got $actual."
    }

    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $package = Join-Path $temp 'pkg'
    [System.IO.Compression.ZipFile]::ExtractToDirectory($archive, $package)
    Copy-Item -LiteralPath (Join-Path $package 'rclone.exe') -Destination $target -Force

    $versionLine = & $target version | Select-Object -First 1
    if ($LASTEXITCODE -ne 0 -or $versionLine -notmatch 'rclone v') {
        throw 'The downloaded engine did not run.'
    }
    Write-Host "Engine ready: $target ($versionLine)"
}
finally {
    Remove-Item -LiteralPath $temp -Recurse -Force -ErrorAction SilentlyContinue
}

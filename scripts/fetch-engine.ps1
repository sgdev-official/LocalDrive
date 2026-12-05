param(
    [string]$Destination
)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'

$version = 'v1.76.0-extra'
$sha256 = 'A9BB4C6F30E7C6F73ABA05D9EA3355C0C540E7ADD2E10480A7C976516DCD2D37'
$url = "https://github.com/gulp79/rclone-extra/releases/download/$version/rclone-windows-amd64.zip"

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
    Write-Host "Downloading rclone-extra $version ..."
    Invoke-WebRequest -Uri $url -OutFile (Join-Path $temp 'rclone.zip')
    $actual = (Get-FileHash -LiteralPath (Join-Path $temp 'rclone.zip') -Algorithm SHA256).Hash
    if ($actual -ne $sha256) {
        throw "Engine checksum mismatch. Expected $sha256, got $actual."
    }

    Expand-Archive -LiteralPath (Join-Path $temp 'rclone.zip') -DestinationPath (Join-Path $temp 'pkg') -Force
    Copy-Item -LiteralPath (Join-Path $temp 'pkg\rclone.exe') -Destination $target -Force

    $versionLine = & $target version | Select-Object -First 1
    if ($LASTEXITCODE -ne 0 -or $versionLine -notmatch 'rclone v') {
        throw 'The downloaded engine did not run.'
    }
    Write-Host "Engine ready: $target ($versionLine)"
}
finally {
    Remove-Item -LiteralPath $temp -Recurse -Force -ErrorAction SilentlyContinue
}

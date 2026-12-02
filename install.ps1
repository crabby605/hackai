param(
    [string]$Version
)

$ErrorActionPreference = "Stop"
$repo = "crabby605/hackai"
$architecture = if ($env:PROCESSOR_ARCHITEW6432) { $env:PROCESSOR_ARCHITEW6432 } else { $env:PROCESSOR_ARCHITECTURE }
if ($architecture -ne "AMD64") {
    throw "HackAI currently ships Windows x64 binaries. Detected architecture: $architecture"
}

if (-not $Version) {
    $Version = (Invoke-RestMethod "https://api.github.com/repos/$repo/releases/latest").tag_name
}
if ($Version -notmatch '^v?[0-9]+\.[0-9]+\.[0-9]+([.-][0-9A-Za-z.-]+)?$') {
    throw "Expected a HackAI release tag such as v0.2.0."
}

$artifact = "hackai-windows-x86_64.exe"
$url = "https://github.com/$repo/releases/download/$Version/$artifact"
$installDir = Join-Path $env:LOCALAPPDATA "HackAI\bin"
$tempDir = Join-Path ([System.IO.Path]::GetTempPath()) ("hackai-" + [guid]::NewGuid())
New-Item -ItemType Directory -Path $tempDir | Out-Null
try {
    $download = Join-Path $tempDir $artifact
    $checksum = Join-Path $tempDir "$artifact.sha256"
    Invoke-WebRequest -UseBasicParsing -Uri $url -OutFile $download
    Invoke-WebRequest -UseBasicParsing -Uri "$url.sha256" -OutFile $checksum
    $expected = ((Get-Content -LiteralPath $checksum -Raw).Trim() -split '\s+')[0]
    if ($expected -notmatch '^[a-fA-F0-9]{64}$' -or (Get-FileHash -LiteralPath $download -Algorithm SHA256).Hash -ne $expected) {
        throw "HackAI download failed SHA-256 verification."
    }

    New-Item -ItemType Directory -Force -Path $installDir | Out-Null
    Move-Item -LiteralPath $download -Destination (Join-Path $installDir "hackai.exe") -Force
    New-Item -ItemType File -Path (Join-Path $installDir "hackai.exe.release") -Force | Out-Null

    $userPath = [Environment]::GetEnvironmentVariable("Path", "User")
    if (($userPath -split ';') -notcontains $installDir) {
        $newPath = (@($installDir, $userPath) | Where-Object { $_ }) -join ';'
        [Environment]::SetEnvironmentVariable("Path", $newPath, "User")
    }
    if (($env:Path -split ';') -notcontains $installDir) {
        $env:Path = "$installDir;$env:Path"
    }

    Write-Host "Installed HackAI $Version to $installDir"
    Write-Host "Run 'hackai --version' to verify the installation."
} finally {
    Remove-Item -LiteralPath $tempDir -Recurse -Force
}

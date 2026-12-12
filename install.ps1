param(
    [string]$Version,
    [switch]$TestInstaller
)

$ErrorActionPreference = "Stop"
$repo = "crabby605/hackai"
$api = "https://api.github.com/repos/$repo"
$architecture = if ($env:PROCESSOR_ARCHITEW6432) { $env:PROCESSOR_ARCHITEW6432 } else { $env:PROCESSOR_ARCHITECTURE }
if ($architecture -ne "AMD64") {
    throw "HackAI currently ships Windows x64 binaries. Detected architecture: $architecture"
}

function Test-ReleaseTag([string]$Tag) {
    $value = $Tag -replace '^v', ''
    if ($value -notmatch '^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.-]+)?$') { return $false }
    $separator = $value.IndexOf('-')
    $prerelease = $null
    $coreValue = $value
    if ($separator -ge 0) {
        $coreValue = $value.Substring(0, $separator)
        $prerelease = $value.Substring($separator + 1)
    }
    $core = $coreValue.Split('.')
    if ($core.Count -ne 3) { return $false }
    foreach ($part in $core) {
        [uint32]$parsed = 0
        if ($part -notmatch '^(0|[1-9][0-9]*)$' -or -not [uint32]::TryParse($part, [ref]$parsed)) { return $false }
    }
    if ($null -ne $prerelease) {
        $identifiers = $prerelease.Split('.')
        foreach ($part in $identifiers) {
            if ($part -notmatch '^[0-9A-Za-z-]+$') { return $false }
            if ($part -match '^[0-9]+$' -and $part.Length -gt 1 -and $part.StartsWith('0')) { return $false }
        }
    }
    return $true
}

function Test-AllowedDownloadHost([Uri]$Uri) {
    return ($Uri.Scheme -eq 'https' -and $Uri.Port -eq 443 -and [string]::IsNullOrEmpty($Uri.UserInfo) -and $Uri.Host -in @(
        'api.github.com', 'github.com', 'release-assets.githubusercontent.com', 'objects.githubusercontent.com'
    ))
}

function Invoke-BoundedDownload([string]$Uri, [string]$Destination, [long]$MaximumBytes) {
    Add-Type -AssemblyName System.Net.Http
    $current = [Uri]$Uri
    $handler = New-Object System.Net.Http.HttpClientHandler
    $handler.AllowAutoRedirect = $false
    $client = [System.Net.Http.HttpClient]::new($handler)
    $client.Timeout = [TimeSpan]::FromSeconds(120)
    $response = $null
    $request = $null
    $downloadStream = $null
    $output = $null
    $downloadSucceeded = $false
    try {
        for ($redirect = 0; $redirect -le 10; $redirect++) {
            if (-not (Test-AllowedDownloadHost $current)) { throw 'Refusing an untrusted download host or non-HTTPS URL.' }
            $request = [System.Net.Http.HttpRequestMessage]::new([System.Net.Http.HttpMethod]::Get, $current)
            $request.Headers.UserAgent.ParseAdd('hackai-installer')
            $response = $client.SendAsync($request, [System.Net.Http.HttpCompletionOption]::ResponseHeadersRead).GetAwaiter().GetResult()
            if ([int]$response.StatusCode -in @(301, 302, 303, 307, 308)) {
                if ($redirect -eq 10 -or -not $response.Headers.Location) { throw 'Download exceeded the redirect limit.' }
                $current = [Uri]::new($current, $response.Headers.Location)
                $response.Dispose()
                $request.Dispose()
                $response = $null
                $request = $null
                continue
            }
            if (-not $response.IsSuccessStatusCode) { throw "Download returned HTTP $([int]$response.StatusCode)." }
            if ($response.Content.Headers.ContentLength -and $response.Content.Headers.ContentLength -gt $MaximumBytes) {
                throw "Download exceeds the $MaximumBytes-byte size limit."
            }
            $downloadStream = $response.Content.ReadAsStreamAsync().GetAwaiter().GetResult()
            $output = [System.IO.File]::Open($Destination, [System.IO.FileMode]::CreateNew, [System.IO.FileAccess]::Write, [System.IO.FileShare]::None)
            $buffer = New-Object byte[] 65536
            [long]$total = 0
            while (($read = $downloadStream.Read($buffer, 0, $buffer.Length)) -gt 0) {
                $total += $read
                if ($total -gt $MaximumBytes) { throw "Download exceeds the $MaximumBytes-byte size limit." }
                $output.Write($buffer, 0, $read)
            }
            $output.Flush($true)
            $downloadSucceeded = $true
            return
        }
        throw 'Download exceeded the redirect limit.'
    } finally {
        if ($output) { $output.Dispose() }
        if ($downloadStream) { $downloadStream.Dispose() }
        if ($response) { $response.Dispose() }
        if ($request) { $request.Dispose() }
        $client.Dispose()
        $handler.Dispose()
        if (-not $downloadSucceeded -and (Test-Path -LiteralPath $Destination)) {
            Remove-Item -LiteralPath $Destination -Force -ErrorAction SilentlyContinue
        }
    }
}

function Assert-SafeInstallPath([string]$Path, [switch]$Directory) {
    $item = Get-Item -LiteralPath $Path -Force -ErrorAction SilentlyContinue
    if ($null -eq $item) { return }
    if (($item.Attributes -band [System.IO.FileAttributes]::ReparsePoint) -ne 0) {
        throw "Refusing to install through a linked path: $Path"
    }
    if ($Directory -and -not $item.PSIsContainer) {
        throw "Install directory is not a directory: $Path"
    }
    if (-not $Directory -and $item.PSIsContainer) {
        throw "Install target is a directory: $Path"
    }
}

function Install-AtomicFile([string]$Source, [string]$Destination) {
    $parent = Split-Path -Parent $Destination
    Assert-SafeInstallPath $parent -Directory
    Assert-SafeInstallPath $Destination
    $staging = Join-Path $parent ('.hackai-install-' + [guid]::NewGuid().ToString('N') + '.tmp')
    $backup = "$staging.previous"
    $inputStream = $null
    $outputStream = $null
    try {
        $inputStream = [System.IO.File]::OpenRead($Source)
        $outputStream = [System.IO.File]::Open($staging, [System.IO.FileMode]::CreateNew, [System.IO.FileAccess]::Write, [System.IO.FileShare]::None)
        $inputStream.CopyTo($outputStream)
        $outputStream.Flush($true)
        $outputStream.Dispose()
        $outputStream = $null
        if (Test-Path -LiteralPath $Destination) {
            # File.Replace requires a non-empty backup path on Windows. Keep
            # the backup beside the staged file, then remove it after swap.
            [System.IO.File]::Replace($staging, $Destination, $backup)
        } else {
            [System.IO.File]::Move($staging, $Destination)
        }
    } finally {
        if ($inputStream) { $inputStream.Dispose() }
        if ($outputStream) { $outputStream.Dispose() }
        if (Test-Path -LiteralPath $staging) { Remove-Item -LiteralPath $staging -Force -ErrorAction SilentlyContinue }
        if (Test-Path -LiteralPath $backup) { Remove-Item -LiteralPath $backup -Force -ErrorAction SilentlyContinue }
    }
}

if ($TestInstaller) {
    if (-not (Test-ReleaseTag 'v0.4.5') -or -not (Test-ReleaseTag '0.4.5-rc.1')) {
        throw 'Windows installer rejected a valid release tag.'
    }
    foreach ($invalidTag in @('v00.4.5', 'v0.4.5-rc..1', 'v0.4.5-rc.01', 'v0.4.5/../../other')) {
        if (Test-ReleaseTag $invalidTag) { throw "Windows installer accepted malformed release tag $invalidTag." }
    }
    $rejectedPath = Join-Path ([System.IO.Path]::GetTempPath()) ("hackai-rejected-" + [guid]::NewGuid())
    $httpsRejected = $false
    try {
        Invoke-BoundedDownload 'http://127.0.0.1/file' $rejectedPath 64
    } catch {
        if ($_.Exception.Message -match 'untrusted download host') { $httpsRejected = $true } else { throw }
    } finally {
        Remove-Item -LiteralPath $rejectedPath -Force -ErrorAction SilentlyContinue
    }
    if (-not $httpsRejected) { throw 'Windows installer accepted a non-HTTPS URL.' }
    if (-not (Test-AllowedDownloadHost ([Uri]'https://github.com/crabby605/hackai'))) { throw 'Windows installer rejected GitHub releases.' }
    if (-not (Test-AllowedDownloadHost ([Uri]'https://release-assets.githubusercontent.com/file'))) { throw 'Windows installer rejected GitHub asset redirects.' }
    if (Test-AllowedDownloadHost ([Uri]'https://github.com:8443/releases')) { throw 'Windows installer accepted a nonstandard port.' }
    if (Test-AllowedDownloadHost ([Uri]'https://user@github.com/releases')) { throw 'Windows installer accepted URL credentials.' }
    if (Test-AllowedDownloadHost ([Uri]'https://example.com/release')) { throw 'Windows installer accepted an untrusted download host.' }
    $atomicDir = Join-Path ([System.IO.Path]::GetTempPath()) ("hackai-atomic-" + [guid]::NewGuid())
    New-Item -ItemType Directory -Path $atomicDir | Out-Null
    try {
        $source = Join-Path $atomicDir 'source'
        $destination = Join-Path $atomicDir 'target'
        Set-Content -LiteralPath $source -Value 'complete replacement' -NoNewline
        Set-Content -LiteralPath $destination -Value 'old file' -NoNewline
        Install-AtomicFile $source $destination
        if ((Get-Content -LiteralPath $destination -Raw) -ne 'complete replacement') {
            throw 'Atomic installer replacement did not produce the expected file.'
        }
        $rejectedDirectory = $false
        try { Assert-SafeInstallPath $destination -Directory } catch { $rejectedDirectory = $true }
        if (-not $rejectedDirectory) { throw 'Installer accepted a non-directory install path.' }
    } finally {
        Remove-Item -LiteralPath $atomicDir -Recurse -Force -ErrorAction SilentlyContinue
    }
    Write-Host 'Windows installer checks passed.'
    exit 0
}

if (-not $Version) {
    $metadataPath = Join-Path ([System.IO.Path]::GetTempPath()) ("hackai-release-" + [guid]::NewGuid() + ".json")
    try {
        Invoke-BoundedDownload "$api/releases/latest" $metadataPath 1048576
        $Version = (Get-Content -LiteralPath $metadataPath -Raw | ConvertFrom-Json).tag_name
    } finally {
        Remove-Item -LiteralPath $metadataPath -Force -ErrorAction SilentlyContinue
    }
}
if (-not (Test-ReleaseTag $Version)) {
    throw "Expected a HackAI release tag such as v0.2.0."
}

$artifact = "hackai-windows-x86_64.exe"
$url = "https://github.com/$repo/releases/download/$Version/$artifact"
$installDir = Join-Path $env:LOCALAPPDATA "HackAI\bin"
$productDir = Split-Path -Parent $installDir
Assert-SafeInstallPath $productDir -Directory
Assert-SafeInstallPath $installDir -Directory
$tempDir = Join-Path ([System.IO.Path]::GetTempPath()) ("hackai-" + [guid]::NewGuid())
New-Item -ItemType Directory -Path $tempDir | Out-Null
try {
    $download = Join-Path $tempDir $artifact
    $checksum = Join-Path $tempDir "$artifact.sha256"
    Invoke-BoundedDownload $url $download 50000000
    Invoke-BoundedDownload "$url.sha256" $checksum 4096
    $expected = ((Get-Content -LiteralPath $checksum -Raw).Trim() -split '\s+')[0]
    if ($expected -notmatch '^[a-fA-F0-9]{64}$' -or (Get-FileHash -LiteralPath $download -Algorithm SHA256).Hash -ne $expected) {
        throw "HackAI download failed SHA-256 verification."
    }

    New-Item -ItemType Directory -Force -Path $installDir | Out-Null
    $installedBinary = Join-Path $installDir "hackai.exe"
    $releaseMarker = "$installedBinary.release"
    Assert-SafeInstallPath $installedBinary
    Assert-SafeInstallPath $releaseMarker
    Install-AtomicFile $download $installedBinary
    $emptyMarker = Join-Path $tempDir 'release-marker'
    [System.IO.File]::WriteAllBytes($emptyMarker, [byte[]]@())
    Install-AtomicFile $emptyMarker $releaseMarker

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

#Requires -Version 5.1
# Bootstrap only. The verified native cadio-installer.exe owns all installation state.
# Uses pure PowerShell and .NET built-in APIs only (zero external runtime or package-manager probes).

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

function Fail {
    param([string]$Message)
    [Console]::Error.WriteLine("Cadio install: $Message")
    exit 1
}

function Show-Usage {
    [Console]::Out.WriteLine(
        'Usage: install.ps1 [--channel stable|beta] [--version VERSION | --local BUNDLE] [--app-dir DIR] [--bin-dir DIR] [--manifest-url URL] [--dry-run | --check] [--json]'
    )
}

function Get-HostArch {
    $arch = $null
    try {
        $arch = [System.Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString()
    } catch {
        $arch = $env:PROCESSOR_ARCHITECTURE
    }
    switch -Regex ($arch) {
        '^(X64|AMD64|x86_64)$' { return 'x86_64' }
        '^(Arm64|ARM64|aarch64)$' { return 'aarch64' }
        default { Fail "unsupported architecture: $arch" }
    }
}

function Ensure-Tls12 {
    $tls12 = [System.Net.SecurityProtocolType]::Tls12
    $proto = $tls12
    try {
        $tls13 = [Enum]::Parse([System.Net.SecurityProtocolType], 'Tls13')
        $proto = $proto -bor $tls13
    } catch {
        # PowerShell 5.1 on older .NET may only expose Tls12.
    }
    [System.Net.ServicePointManager]::SecurityProtocol = $proto
}

function Fetch-Asset {
    param(
        [string]$Uri,
        [string]$Destination,
        [int]$TimeoutSec = 180
    )
    $parsed = $null
    if (-not [System.Uri]::TryCreate($Uri, [System.UriKind]::Absolute, [ref]$parsed)) {
        Fail "invalid release URL: $Uri"
    }
    if ($parsed.Scheme -eq 'file') {
        $src = $parsed.LocalPath
        if (-not (Test-Path -LiteralPath $src -PathType Leaf)) {
            Fail "missing local release asset: $src"
        }
        Copy-Item -LiteralPath $src -Destination $Destination -Force
        return
    }
    if ($parsed.Scheme -ne 'https') {
        Fail "release downloads require HTTPS: $Uri"
    }
    Ensure-Tls12
    $params = @{
        Uri             = $Uri
        OutFile         = $Destination
        TimeoutSec      = $TimeoutSec
        MaximumRedirection = 5
    }
    if ($PSVersionTable.PSVersion.Major -lt 6) {
        $params['UseBasicParsing'] = $true
    }
    $response = Invoke-WebRequest @params
    if ($null -ne $response -and $null -ne $response.BaseResponse -and $null -ne $response.BaseResponse.ResponseUri) {
        if ($response.BaseResponse.ResponseUri.Scheme -ne 'https') {
            Fail "refused non-HTTPS redirect"
        }
    }
}

function Test-IsReparsePoint {
    param([string]$Path)
    if (-not (Test-Path -LiteralPath $Path)) {
        return $false
    }
    $item = Get-Item -LiteralPath $Path -Force
    return (($item.Attributes -band [System.IO.FileAttributes]::ReparsePoint) -ne 0)
}

function Extract-InstallerFromZip {
    param(
        [string]$ArchivePath,
        [string]$EntryPath,
        [string]$DestinationPath
    )
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $zip = [System.IO.Compression.ZipFile]::OpenRead($ArchivePath)
    try {
        $entry = $zip.GetEntry($EntryPath)
        if ($null -eq $entry) {
            Fail "release lacks native installer ($EntryPath)"
        }
        $inStream = $entry.Open()
        try {
            $outStream = [System.IO.File]::Open(
                $DestinationPath,
                [System.IO.FileMode]::CreateNew,
                [System.IO.FileAccess]::Write,
                [System.IO.FileShare]::None
            )
            try {
                $inStream.CopyTo($outStream)
            } finally {
                $outStream.Dispose()
            }
        } finally {
            $inStream.Dispose()
        }
    } finally {
        $zip.Dispose()
    }
}

function Invoke-Bootstrap {
    param([string[]]$RawArgs = @())

    $channel = ''
    $pin = ''
    $bundle = ''
    $appDir = ''
    $manifestUrl = ''
    $forward = New-Object System.Collections.Generic.List[string]

    for ($i = 0; $i -lt $RawArgs.Count; $i++) {
        $arg = $RawArgs[$i]
        switch -Wildcard ($arg) {
            '--channel' {
                if ($i + 1 -ge $RawArgs.Count) { Fail 'missing channel' }
                $i++
                $channel = $RawArgs[$i]
                $forward.Add('--channel')
                $forward.Add($channel)
            }
            '--channel=*' {
                $channel = $arg.Substring('--channel='.Length)
                $forward.Add($arg)
            }
            '--version' {
                if ($i + 1 -ge $RawArgs.Count) { Fail 'missing version' }
                $i++
                $pin = $RawArgs[$i]
                $forward.Add('--version')
                $forward.Add($pin)
            }
            '--version=*' {
                $pin = $arg.Substring('--version='.Length)
                $forward.Add($arg)
            }
            '--local' {
                if ($i + 1 -ge $RawArgs.Count) { Fail 'missing bundle' }
                $i++
                $bundle = $RawArgs[$i]
                $forward.Add('--local')
                $forward.Add($bundle)
            }
            '--local=*' {
                $bundle = $arg.Substring('--local='.Length)
                $forward.Add($arg)
            }
            '--app-dir' {
                if ($i + 1 -ge $RawArgs.Count) { Fail 'missing app directory' }
                $i++
                $appDir = $RawArgs[$i]
                $forward.Add('--app-dir')
                $forward.Add($appDir)
            }
            '--app-dir=*' {
                $appDir = $arg.Substring('--app-dir='.Length)
                $forward.Add($arg)
            }
            '--manifest-url' {
                if ($i + 1 -ge $RawArgs.Count) { Fail 'missing manifest URL' }
                $i++
                $manifestUrl = $RawArgs[$i]
                $forward.Add('--manifest-url')
                $forward.Add($manifestUrl)
            }
            '--manifest-url=*' {
                $manifestUrl = $arg.Substring('--manifest-url='.Length)
                $forward.Add($arg)
            }
            '--bin-dir' {
                if ($i + 1 -ge $RawArgs.Count) { Fail 'missing bin directory' }
                $i++
                $forward.Add('--bin-dir')
                $forward.Add($RawArgs[$i])
            }
            '--install-dir' {
                if ($i + 1 -ge $RawArgs.Count) { Fail 'missing install directory' }
                $i++
                $forward.Add('--install-dir')
                $forward.Add($RawArgs[$i])
            }
            '--bin-dir=*' { $forward.Add($arg) }
            '--install-dir=*' { $forward.Add($arg) }
            '--dry-run' { $forward.Add($arg) }
            '--check' { $forward.Add($arg) }
            '--json' { $forward.Add($arg) }
            '-h' { Show-Usage; exit 0 }
            '--help' { Show-Usage; exit 0 }
            default { Fail "unknown bootstrap option: $arg" }
        }
    }

    if (-not [string]::IsNullOrEmpty($bundle)) {
        $localHelper = Join-Path $bundle 'bin\cadio-installer.exe'
        if (-not (Test-Path -LiteralPath $localHelper -PathType Leaf)) {
            Fail "local bundle lacks native installer: $localHelper"
        }
        $localArgs = $forward.ToArray()
        & $localHelper @localArgs
        exit $LASTEXITCODE
    }

    $localAppData = $env:LOCALAPPDATA
    if ([string]::IsNullOrEmpty($localAppData)) {
        if (-not [string]::IsNullOrEmpty($env:USERPROFILE)) {
            $localAppData = Join-Path $env:USERPROFILE 'AppData\Local'
        } else {
            Fail 'LOCALAPPDATA and USERPROFILE are missing'
        }
    }
    $defaultRoot = Join-Path $localAppData 'Programs'

    if ([string]::IsNullOrEmpty($channel)) {
        $receiptRoot = if ([string]::IsNullOrEmpty($appDir)) { $defaultRoot } else { $appDir }
        $receipt = Join-Path $receiptRoot '.cadio-install.json'
        $channel = 'stable'
        if ((Test-Path -LiteralPath $receipt -PathType Leaf) -and (-not (Test-IsReparsePoint $receipt))) {
            $receiptText = Get-Content -LiteralPath $receipt -Raw -Encoding UTF8
            if ($receiptText -match '"channel"\s*:\s*"beta"') {
                $channel = 'beta'
            }
        }
    }

    $fallbackFeedName = ''
    switch ($channel) {
        'stable' { $feedName = 'latest.json'; $source = 'latest/download' }
        'beta'   { $feedName = 'beta-v2.json'; $fallbackFeedName = 'beta.json'; $source = 'download/beta' }
        default  { Fail 'expected stable or beta' }
    }

    $arch = Get-HostArch
    $target = "$arch-pc-windows-msvc"
    $base = 'https://github.com/thinksmart-systems/cadio/releases'

    if (-not [string]::IsNullOrEmpty($pin)) {
        $pin = $pin.TrimStart('v')
        if ($pin -notmatch '^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(-beta\.(0|[1-9][0-9]*)(\.(0|[1-9][0-9]*))?)?$') {
            Fail 'invalid version'
        }
        $source = "download/v$pin"
        if ($channel -eq 'beta') {
            $feedName = 'beta.json'
            $fallbackFeedName = ''
        }
    }

    $tmp = Join-Path ([System.IO.Path]::GetTempPath()) ("cadio-bootstrap-" + [System.Guid]::NewGuid().ToString('N'))
    New-Item -ItemType Directory -Path $tmp | Out-Null
    try {
        $feedPath = Join-Path $tmp 'feed.json'
        $checksumsPath = Join-Path $tmp 'checksums.txt'
        $archivePath = Join-Path $tmp 'archive.zip'
        $installerPath = Join-Path $tmp 'cadio-installer.exe'

        if (-not [string]::IsNullOrEmpty($manifestUrl)) {
            Fetch-Asset -Uri $manifestUrl -Destination $feedPath -TimeoutSec 180
        } elseif (-not [string]::IsNullOrEmpty($fallbackFeedName)) {
            try {
                Fetch-Asset -Uri "$base/$source/$feedName" -Destination $feedPath -TimeoutSec 180
            } catch {
                $statusCode = $null
                if ($null -ne $_.Exception -and $null -ne $_.Exception.Response) {
                    try { $statusCode = [int]$_.Exception.Response.StatusCode } catch {}
                }
                if ($statusCode -eq 404) {
                    Fetch-Asset -Uri "$base/$source/$fallbackFeedName" -Destination $feedPath -TimeoutSec 180
                } else {
                    throw
                }
            }
        } else {
            Fetch-Asset -Uri "$base/$source/$feedName" -Destination $feedPath -TimeoutSec 180
        }

        $feedJson = Get-Content -LiteralPath $feedPath -Raw -Encoding UTF8 | ConvertFrom-Json
        if ($feedJson.product -ne 'cadio' -or $feedJson.schema_version -ne 1 -or $feedJson.channel -ne $channel) {
            Fail 'invalid channel manifest'
        }
        $version = [string]$feedJson.version
        if ($version -notmatch '^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(-beta\.(0|[1-9][0-9]*)(\.(0|[1-9][0-9]*))?)?$') {
            Fail 'invalid channel manifest version'
        }
        if ((-not [string]::IsNullOrEmpty($pin)) -and ($pin -ne $version)) {
            Fail 'version mismatch'
        }

        $archiveName = "cadio-$version-$target.zip"

        $localMirrorUri = $null
        if (-not [string]::IsNullOrEmpty($manifestUrl)) {
            $parsedManifest = $null
            if ([System.Uri]::TryCreate($manifestUrl, [System.UriKind]::Absolute, [ref]$parsedManifest) -and $parsedManifest.Scheme -eq 'file') {
                $localDir = Split-Path -Parent $parsedManifest.LocalPath
                $localMirrorUri = $localDir
            }
        }

        if ($null -ne $localMirrorUri) {
            $checksumsUri = ([System.Uri](Join-Path $localMirrorUri 'checksums.txt')).AbsoluteUri
            $archiveUri = ([System.Uri](Join-Path $localMirrorUri $archiveName)).AbsoluteUri
        } else {
            $releaseBase = "$base/download/v$version"
            $checksumsUri = "$releaseBase/checksums.txt"
            $archiveUri = "$releaseBase/$archiveName"
        }

        Fetch-Asset -Uri $checksumsUri -Destination $checksumsPath -TimeoutSec 180
        $expected = ''
        foreach ($line in (Get-Content -LiteralPath $checksumsPath -Encoding UTF8)) {
            if ($line -match '^([0-9a-f]{64})  (\S+)$') {
                if ($Matches[2] -eq $archiveName) {
                    $expected = $Matches[1]
                    break
                }
            }
        }
        if ($expected.Length -ne 64) {
            Fail "no release for $target"
        }

        Fetch-Asset -Uri $archiveUri -Destination $archivePath -TimeoutSec 1800
        $actual = (Get-FileHash -LiteralPath $archivePath -Algorithm SHA256).Hash.ToLowerInvariant()
        if ($actual -ne $expected) {
            Fail 'archive checksum mismatch'
        }

        Extract-InstallerFromZip -ArchivePath $archivePath -EntryPath 'Cadio/bin/cadio-installer.exe' -DestinationPath $installerPath

        $installerArgs = New-Object System.Collections.Generic.List[string]
        $installerArgs.Add('--bootstrap-manifest')
        $installerArgs.Add($feedPath)
        $installerArgs.Add('--bootstrap-archive')
        $installerArgs.Add($archivePath)
        foreach ($item in $forward) {
            $installerArgs.Add($item)
        }
        $installerArgArray = $installerArgs.ToArray()
        & $installerPath @installerArgArray
        exit $LASTEXITCODE
    } finally {
        if (Test-Path -LiteralPath $tmp) {
            Remove-Item -LiteralPath $tmp -Recurse -Force -ErrorAction SilentlyContinue
        }
    }
}

Invoke-Bootstrap -RawArgs $args

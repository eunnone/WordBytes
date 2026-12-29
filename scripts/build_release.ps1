#Requires -Version 5.1
<#
.SYNOPSIS
    Build a self-contained WordBytes Windows release folder and zip.

.DESCRIPTION
    Produces dist\WordBytes-v<Version>-windows\ and .zip containing:
      - wordbytes.exe (release build)
      - data\wordbytes.seed.db (vocabulary kept, statuses reset, user data cleared)
      - lemmatizer\python\ (embedded CPython + spaCy + German model, default MD)
      - README.txt and THIRD_PARTY_NOTICES.txt

    The lemmatizer runtime is cached in .release-cache\, so repeated builds do
    not re-download Python/spaCy. Requires Rust/Cargo and internet access on the
    first build (or a warmed cache).

.PARAMETER Version
    Release version label, e.g. "0.1.0" or "0.1.0-rc.1". Defaults to Cargo.toml version.

.PARAMETER SourceDb
    Existing database whose vocabulary becomes the seed. Default: data\wordbytes.db.

.PARAMETER SpacyModel
    German spaCy model to bundle. Default: de_core_news_md.

.EXAMPLE
    powershell -ExecutionPolicy Bypass -File scripts\build_release.ps1 -Version 0.1.0-rc.1

.EXAMPLE
    powershell -ExecutionPolicy Bypass -File scripts\build_release.ps1 -SkipTests -SkipLemmatizer
#>
[CmdletBinding()]
param(
    [string]$Version = "",
    [string]$SourceDb = "data\wordbytes.db",
    [string]$SpacyModel = "de_core_news_md",
    [string]$SpacyVersion = "3.8.18",
    [string]$ModelVersion = "3.8.0",
    [string]$PythonVersion = "3.12.9",
    [string]$OutputDir = "dist",
    [switch]$SkipTests,
    [switch]$SkipBuild,
    [switch]$SkipLemmatizer,
    [switch]$RefreshLemmatizer,
    [switch]$SkipZip
)

$ErrorActionPreference = "Stop"
$ProgressPreference = "SilentlyContinue"

$scriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$repoRoot = Split-Path -Parent $scriptDir
Push-Location $repoRoot
try {
    function Invoke-Checked {
        param([string]$Description, [scriptblock]$Action)
        Write-Host "==> $Description"
        & $Action
        if ($LASTEXITCODE -ne 0) {
            throw "$Description failed (exit code $LASTEXITCODE)."
        }
    }

    function Get-File {
        param([string]$Url, [string]$Destination)
        if (Test-Path -LiteralPath $Destination) {
            return
        }
        $parent = Split-Path -Parent $Destination
        if ($parent -and -not (Test-Path -LiteralPath $parent)) {
            New-Item -ItemType Directory -Force -Path $parent | Out-Null
        }
        $partial = "$Destination.part"
        if (Test-Path -LiteralPath $partial) { Remove-Item -LiteralPath $partial -Force }
        Write-Host "    downloading $Url"
        $oldProgress = $ProgressPreference
        $ProgressPreference = "SilentlyContinue"
        try {
            Invoke-WebRequest -Uri $Url -OutFile $partial -UseBasicParsing
        } finally {
            $ProgressPreference = $oldProgress
        }
        Move-Item -LiteralPath $partial -Destination $Destination -Force
    }

    function Remove-Pycache {
        param([string]$Root)
        Get-ChildItem -LiteralPath $Root -Recurse -Directory -Force -ErrorAction SilentlyContinue |
            Where-Object { $_.Name -eq "__pycache__" } |
            Sort-Object { $_.FullName.Length } -Descending |
            ForEach-Object { Remove-Item -LiteralPath $_.FullName -Recurse -Force -ErrorAction SilentlyContinue }
    }

    # Version: explicit or from Cargo.toml.
    if (-not $Version) {
        $cargoToml = Get-Content -Raw -LiteralPath (Join-Path $repoRoot "Cargo.toml")
        $match = [regex]::Match($cargoToml, '(?m)^\s*version\s*=\s*"([^"]+)"')
        if (-not $match.Success) { throw "Could not read version from Cargo.toml" }
        $Version = $match.Groups[1].Value
    }
    $releaseName = "WordBytes-v$Version-windows"
    $outputRoot = Join-Path $repoRoot $OutputDir
    $stage = Join-Path $outputRoot $releaseName
    $zipPath = Join-Path $outputRoot "$releaseName.zip"
    $cacheRoot = Join-Path $repoRoot ".release-cache"
    $sourceDbPath = if (Test-Path -LiteralPath $SourceDb) {
        (Resolve-Path -LiteralPath $SourceDb).Path
    } else {
        Join-Path $repoRoot $SourceDb
    }
    if (-not (Test-Path -LiteralPath $sourceDbPath)) {
        throw "Source database not found: $sourceDbPath"
    }
    if ([string]::IsNullOrWhiteSpace($SpacyModel)) { throw "SpacyModel must not be empty." }

    if ($stage -and (Test-Path -LiteralPath $stage)) { Remove-Item -LiteralPath $stage -Recurse -Force }
    if (Test-Path -LiteralPath $zipPath) { Remove-Item -LiteralPath $zipPath -Force }
    New-Item -ItemType Directory -Force -Path $stage | Out-Null
    New-Item -ItemType Directory -Force -Path (Join-Path $stage "data") | Out-Null
    New-Item -ItemType Directory -Force -Path $cacheRoot | Out-Null

    # 1. Release binary.
    if (-not $SkipBuild) {
        $running = Get-Process wordbytes -ErrorAction SilentlyContinue
        if ($running) {
            throw "A wordbytes.exe process is running. Close it before building the release exe."
        }
        if (-not $SkipTests) {
            Invoke-Checked "Running test suite (cargo test --locked)" { cargo test --locked }
        }
        Invoke-Checked "Building release exe (cargo build --release --locked)" { cargo build --release --locked }
    }
    $builtExe = Join-Path $repoRoot "target\release\wordbytes.exe"
    if (-not (Test-Path -LiteralPath $builtExe)) {
        throw "Release binary not found at $builtExe (run without -SkipBuild first)."
    }
    Copy-Item -LiteralPath $builtExe -Destination (Join-Path $stage "wordbytes.exe") -Force

    # 2. Bundled lemmatizer runtime (embedded CPython + spaCy + model), cached.
    $cacheKey = "lemmatizer-py$PythonVersion-$SpacyModel-$ModelVersion-spacy$SpacyVersion"
    $lemmaCache = Join-Path $cacheRoot $cacheKey
    $embeddedPython = Join-Path $lemmaCache "python\python.exe"
    if ($SkipLemmatizer) {
        Write-Host "==> Skipping lemmatizer bundle (-SkipLemmatizer)"
    } else {
        if ($RefreshLemmatizer -or -not (Test-Path -LiteralPath $embeddedPython)) {
            Write-Host "==> Building bundled lemmatizer ($SpacyModel, spaCy $SpacyVersion, Python $PythonVersion)"
            if (Test-Path -LiteralPath $lemmaCache) { Remove-Item -LiteralPath $lemmaCache -Recurse -Force }
            $working = "$lemmaCache.building"
            if (Test-Path -LiteralPath $working) { Remove-Item -LiteralPath $working -Recurse -Force }
            New-Item -ItemType Directory -Force -Path (Join-Path $working "python") | Out-Null
            $pythonZip = Join-Path $working "python-embed.zip"
            $embedUrl = "https://www.python.org/ftp/python/$PythonVersion/python-$PythonVersion-embed-amd64.zip"
            Get-File -Url $embedUrl -Destination (Join-Path $cacheRoot "python-$PythonVersion-embed-amd64.zip")
            Copy-Item -LiteralPath (Join-Path $cacheRoot "python-$PythonVersion-embed-amd64.zip") -Destination $pythonZip -Force
            $pyDir = Join-Path $working "python"
            Expand-Archive -LiteralPath $pythonZip -DestinationPath $pyDir -Force
            Remove-Item -LiteralPath $pythonZip -Force

            $pth = Get-ChildItem -LiteralPath $pyDir -Filter "python*._pth" | Select-Object -First 1
            if (-not $pth) { throw "Embeddable Python ._pth file not found in $pyDir" }
            $zipName = $pth.Name -replace '\._pth$', '.zip'
            @(
                $zipName
                "."
                "Lib\site-packages"
                "import site"
            ) | Set-Content -LiteralPath $pth.FullName -Encoding Ascii

            $py = Join-Path $pyDir "python.exe"
            $getPip = Join-Path $cacheRoot "get-pip.py"
            Get-File -Url "https://bootstrap.pypa.io/get-pip.py" -Destination $getPip
            Invoke-Checked "Bootstrapping pip in embedded Python" {
                & $py $getPip --no-warn-script-location --disable-pip-version-check
            }
            $modelWheelUrl = "https://github.com/explosion/spacy-models/releases/download/$SpacyModel-$ModelVersion/$SpacyModel-$ModelVersion-py3-none-any.whl"
            Invoke-Checked "Installing spaCy $SpacyVersion and $SpacyModel $ModelVersion" {
                & $py -m pip install --no-cache-dir --disable-pip-version-check --no-warn-script-location `
                    --only-binary=:all: "spacy==$SpacyVersion" $modelWheelUrl
            }
            Invoke-Checked "Verifying bundled Python, spaCy and model" {
                & $py -c "import importlib.util, sys, spacy; assert importlib.util.find_spec(sys.argv[1]), 'model missing'; nlp = spacy.load(sys.argv[1]); print('spaCy', spacy.__version__, 'model', nlp.meta['name'], nlp.meta['version'])" $SpacyModel
            }
            Remove-Pycache -Root $pyDir
            $notice = @(
                "WordBytes bundled lemmatizer runtime",
                "Python $PythonVersion (PSF License; see python\LICENSE.txt if included)",
                "spaCy $SpacyVersion (MIT)",
                "$SpacyModel $ModelVersion (MIT)",
                "Other wheels installed in python\Lib\site-packages retain their own licenses;"
                "see the *.dist-info directories for full metadata."
            ) -join "`r`n"
            Set-Content -LiteralPath (Join-Path $working "THIRD_PARTY_NOTICES.txt") -Value $notice -Encoding UTF8
            if (Test-Path -LiteralPath $lemmaCache) { Remove-Item -LiteralPath $lemmaCache -Recurse -Force }
            Move-Item -LiteralPath $working -Destination $lemmaCache
        } else {
            Write-Host "==> Reusing cached lemmatizer runtime: $lemmaCache"
        }
        Copy-Item -LiteralPath $lemmaCache -Destination (Join-Path $stage "lemmatizer") -Recurse -Force
        $embeddedPython = Join-Path $stage "lemmatizer\python\python.exe"
    }

    # 3. Clean seed database.
    $seedPython = $embeddedPython
    if (-not (Test-Path -LiteralPath $seedPython)) {
        $seedPython = (Get-Command python -ErrorAction SilentlyContinue | Select-Object -First 1 -ExpandProperty Source)
    }
    if (-not $seedPython) {
        throw "Python is required to build the seed database (or run with the bundled lemmatizer enabled)."
    }
    $seedOut = Join-Path $stage "data\wordbytes.seed.db"
    Invoke-Checked "Building clean seed database" {
        & $seedPython (Join-Path $repoRoot "scripts\build_seed_db.py") --source $sourceDbPath --out $seedOut
    }

    # 4. Release notes / notices.
    $releaseReadme = Join-Path $repoRoot "docs\RELEASE_README.txt"
    if (-not (Test-Path -LiteralPath $releaseReadme)) {
        throw "End-user release README not found: $releaseReadme"
    }
    Copy-Item -LiteralPath $releaseReadme -Destination (Join-Path $stage "README.txt") -Force
    if (Test-Path -LiteralPath (Join-Path $repoRoot "LICENSE")) {
        Copy-Item -LiteralPath (Join-Path $repoRoot "LICENSE") -Destination (Join-Path $stage "LICENSE") -Force
    }

    # 5. Zip and checksum.
    if (-not $SkipZip) {
        Write-Host "==> Creating $zipPath"
        Compress-Archive -Path $stage -DestinationPath $zipPath -CompressionLevel Optimal -Force
        $hash = (Get-FileHash -LiteralPath $zipPath -Algorithm SHA256).Hash.ToLowerInvariant()
        Set-Content -LiteralPath "$zipPath.sha256" -Value "$hash  $(Split-Path -Leaf $zipPath)" -Encoding Ascii
        $zipMb = [math]::Round((Get-Item -LiteralPath $zipPath).Length / 1MB, 1)
        Write-Host ""
        Write-Host "Release ready:"
        Write-Host "  Folder: $stage"
        Write-Host "  Zip:    $zipPath ($zipMb MiB)"
        Write-Host "  SHA256: $hash"
    } else {
        Write-Host ""
        Write-Host "Release folder ready: $stage (-SkipZip)"
    }
} finally {
    Pop-Location
}

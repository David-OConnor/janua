param(
    # Skip Authenticode signing. Unsigned builds are blocked by Smart App Control, and warned on by
    # SmartScreen, so only use this for local test packages.
    [switch]$Unsigned
)

$ErrorActionPreference = "Stop"
Set-StrictMode -Version Latest
$appName = "janua"

. (Join-Path $PSScriptRoot "win_exe_signing.ps1")

function Copy-LadybirdRuntime {
    param([string]$Stage)

    $engine = Get-Content -LiteralPath "src/engine/mod.rs" -Raw
    if ($engine -notmatch '(?m)^const VERSION: &str = "([^"]+)";') {
        throw "Could not read the required Ladybird version."
    }
    $required = $Matches[1]

    $hub = $env:JANUA_HUB
    if (-not $hub) {
        $hub = foreach ($base in $env:ProgramFiles, $env:LOCALAPPDATA) {
            foreach ($dir in "Ladybird", "Programs\Ladybird") {
                $path = Join-Path $base "$dir\bin\ladybird-hub.exe"
                if (Test-Path -LiteralPath $path -PathType Leaf) { $path }
            }
        }
        $hub = $hub | Select-Object -First 1
    }
    if (-not $hub) { throw "Install Ladybird $required or set JANUA_HUB to its ladybird-hub.exe." }

    $source = (Get-Item -LiteralPath $hub).Directory
    $bin = New-Item -ItemType Directory -Path (Join-Path $Stage "ladybird\bin")
    $share = New-Item -ItemType Directory -Path (Join-Path $Stage "ladybird\share\Lagom")
    $helpers = @(
        "audio", "camera", "gpu", "hub", "image", "media",
        "net", "probe", "render", "screen", "video", "webrtc"
    )
    foreach ($name in $helpers) {
        Copy-Item -LiteralPath (Join-Path $source.FullName "ladybird-$name.exe") -Destination $bin.FullName
    }

    # DLLs imported by the helpers and their dependencies, excluding the Qt frontend.
    $libraries = @(
        "icudt78", "icuin78", "icuuc78",
        "avcodec-ladybird-63", "avutil-ladybird-61", "swresample-ladybird-7",
        "msvcp140", "vcruntime140", "vcruntime140_1"
    )
    foreach ($name in $libraries) {
        Copy-Item -LiteralPath (Join-Path $source.FullName "$name.dll") -Destination $bin.FullName
    }

    # Janua also imports this DLL, before it can start the Hub.
    Copy-Item -LiteralPath (Join-Path $bin.FullName "vcruntime140.dll") -Destination $Stage

    foreach ($dir in "fonts", "icons", "ladybird", "themes") {
        $assets = Join-Path $source.Parent.FullName "share\Lagom\$dir"
        Copy-Item -LiteralPath $assets -Destination $share.FullName -Recurse
    }
    foreach ($file in "WebCompat.json", "LICENSES.txt.br") {
        if (-not (Test-Path -LiteralPath (Join-Path $share.FullName "ladybird\$file") -PathType Leaf)) {
            throw "Ladybird resource $file is missing."
        }
    }

    $reported = & (Join-Path $bin.FullName "ladybird-hub.exe") --version
    if ($LASTEXITCODE -ne 0 -or $reported -ne "Version $required") {
        throw "The bundled Hub must report Ladybird $required. Got '$reported'. Check JANUA_HUB."
    }
}

Push-Location -LiteralPath $PSScriptRoot
try {
    # The version is defined in one place only: Cargo.toml's `[package] version`. Read it from there,
    # so a release never ships under a version that disagrees with the one the app reports.
    $manifest = Get-Content -LiteralPath "Cargo.toml" -Raw
    $packageMatch = [regex]::Match($manifest, '(?ms)^\[package\]\s*\r?\n(?<body>.*?)(?=^\[|\z)')
    $versionMatch = [regex]::Match($packageMatch.Groups['body'].Value, '(?m)^\s*version\s*=\s*"([^"]+)"')
    if (-not $versionMatch.Success) { throw "Could not read the version from Cargo.toml" }
    # Archive names use underscores, e.g. 0.1.0 -> 0_1_0.
    $version = $versionMatch.Groups[1].Value -replace '\.', '_'
    $outDir = "target\release"
    $exe    = Join-Path $outDir "${appName}.exe"
    $readme = "README.md"
    $setup = "install_scripts/setup_${appName}.ps1"
    $setupLauncher = "install_scripts/setup_${appName}.bat"

    cargo build --release
    if ($LASTEXITCODE -ne 0) {
        throw "cargo build failed with exit code $LASTEXITCODE."
    }

    # Sign only staged copies. Keep the original Ladybird installation intact.
    $stage = (New-Item -ItemType Directory -Path (Join-Path $outDir ([IO.Path]::GetRandomFileName()))).FullName
    try {
        Copy-Item -LiteralPath $exe, $readme, $setupLauncher -Destination $stage
        $setup = Copy-ForSigning $setup $stage
        Copy-LadybirdRuntime $stage
        $sign = "$stage\janua.exe", "$stage\vcruntime140.dll", "$stage\ladybird\bin", $setup
        Invoke-Sign -Paths $sign -Unsigned:$Unsigned

        $archive = "${appName}_${version}_win.zip"
        Compress-Archive -Path "$stage\*" -DestinationPath $archive -Force
    } finally {
        Remove-Item -LiteralPath $stage -Recurse -Force
    }

    # Keep Janua's glibc baseline. The bundled Hub has its own system requirements.
    $wslDistro = "Ubuntu-22.04"
    # `wsl -l` writes UTF-16, which PowerShell reads with embedded nulls; strip them before comparing.
    $wslDistros = (wsl.exe -l -q) | ForEach-Object { ($_ -replace "`0", "").Trim() } | Where-Object { $_ }
    if ($LASTEXITCODE -ne 0) {
        throw "Could not list WSL instances (exit code $LASTEXITCODE)."
    }
    if ($wslDistros -notcontains $wslDistro) {
        throw "The WSL instance '$wslDistro' was not found, so the Linux release was not built. It must be Ubuntu 22.04. Installed instances: $($wslDistros -join ', ')"
    }

    # `--exec` skips the distro's shell, so os-release is read as-is and parsed here.
    $wslOsRelease = wsl.exe -d $wslDistro --exec cat /etc/os-release
    if ($LASTEXITCODE -ne 0) {
        throw "Could not read /etc/os-release in '$wslDistro' (exit code $LASTEXITCODE)."
    }
    $wslVersion = $wslOsRelease | Select-String -Pattern '^VERSION_ID="?([^"]+)"?' |
        ForEach-Object { $_.Matches[0].Groups[1].Value } | Select-Object -First 1
    if ($wslVersion -ne "22.04") {
        throw "The WSL instance '$wslDistro' is not Ubuntu 22.04 (VERSION_ID: '$wslVersion'), so the Linux release was not built."
    }

    # A login shell, so ~/.profile puts cargo on the PATH.
    wsl.exe -d $wslDistro --cd $PSScriptRoot -- bash -l ./make_release.sh
    if ($LASTEXITCODE -ne 0) {
        throw "make_release.sh failed in WSL ($wslDistro) with exit code $LASTEXITCODE."
    }
} finally {
    Pop-Location
}

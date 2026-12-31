$ErrorActionPreference = "Stop"
Set-StrictMode -Version Latest

$installDir = Join-Path $env:LOCALAPPDATA "Programs\Janua"
$target = Join-Path $installDir "janua.exe"

$required = @(
    "janua.exe", "vcruntime140.dll",
    "ladybird\bin\ladybird-hub.exe", "ladybird\bin\ladybird-render.exe",
    "ladybird\share\Lagom\ladybird\WebCompat.json"
)
foreach ($file in $required) {
    if (-not (Test-Path -LiteralPath (Join-Path $PSScriptRoot $file) -PathType Leaf)) {
        throw "Extract the full release before running setup. $file is missing."
    }
}

if (Get-Process -Name janua -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $target }) {
    throw "Close Janua before installing the update."
}

[IO.Directory]::CreateDirectory($installDir) | Out-Null
if ($PSScriptRoot -ne $installDir) {
    $runtime = Join-Path $installDir "ladybird"
    $stage = Join-Path $installDir ([IO.Path]::GetRandomFileName())
    $previous = Join-Path $stage "previous"
    New-Item -ItemType Directory -Path $stage | Out-Null

    try {
        foreach ($item in "ladybird", "vcruntime140.dll", "janua.exe") {
            Copy-Item -LiteralPath (Join-Path $PSScriptRoot $item) -Destination $stage -Recurse
        }

        # Replace the entire runtime so updates don't leave obsolete DLLs behind.
        if (Test-Path -LiteralPath $runtime) {
            if (((Get-Item -LiteralPath $runtime).Attributes -band [IO.FileAttributes]::ReparsePoint) -or
                -not (Test-Path -LiteralPath "$runtime\bin\ladybird-hub.exe" -PathType Leaf)) {
                throw "Cannot replace an unrecognized folder at $runtime."
            }

            Move-Item -LiteralPath $runtime -Destination $previous
        }

        Move-Item -LiteralPath "$stage\ladybird" -Destination $installDir
        Move-Item -LiteralPath "$stage\vcruntime140.dll", "$stage\janua.exe" -Destination $installDir -Force
    } finally {
        if ((Test-Path -LiteralPath $previous) -and -not (Test-Path -LiteralPath $runtime)) {
            Move-Item -LiteralPath $previous -Destination $runtime
        }

        Remove-Item -LiteralPath $stage -Recurse -Force
    }
}

$programs = [Environment]::GetFolderPath("Programs")
[IO.Directory]::CreateDirectory($programs) | Out-Null
$shell = New-Object -ComObject WScript.Shell
try {
    $shortcut = $shell.CreateShortcut((Join-Path $programs "Janua.lnk"))
    $shortcut.TargetPath = $target
    $shortcut.WorkingDirectory = $installDir
    $shortcut.IconLocation = "$target,0"
    $shortcut.Description = "Janua web browser"
    $shortcut.Save()
} finally {
    [Runtime.InteropServices.Marshal]::ReleaseComObject($shell) | Out-Null
}

Write-Host "Janua is installed in $installDir."

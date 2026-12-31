$ErrorActionPreference = "Stop"
Set-StrictMode -Version Latest

$source = Join-Path $PSScriptRoot "janua.exe"
$installDir = Join-Path $env:LOCALAPPDATA "Programs\Janua"
$target = Join-Path $installDir "janua.exe"

if (-not (Test-Path -LiteralPath $source -PathType Leaf)) {
    throw "Extract the release before running setup. janua.exe is missing."
}

if (Get-Process -Name janua -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $target }) {
    throw "Close Janua before installing the update."
}

[IO.Directory]::CreateDirectory($installDir) | Out-Null
if ($source -ne $target) {
    Copy-Item -LiteralPath $source -Destination $target -Force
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

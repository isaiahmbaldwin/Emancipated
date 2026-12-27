param([switch]$Prepared)
$ErrorActionPreference='Stop'
Set-Location $PSScriptRoot
if (!$Prepared) { & "$PSScriptRoot\prepare.ps1" }
$assets=(Get-Content -Raw assets.json | ConvertFrom-Json).PSObject.Properties
if ($Prepared) {
    foreach ($asset in $assets) {
        if ((Get-FileHash -LiteralPath $asset.Name).Hash -ne $asset.Value) {throw "Invalid asset $($asset.Name)"}
    }
    cargo build --release --locked --offline
} else {
    cargo build --release --locked
}
if ($LASTEXITCODE -ne 0) {throw "Rust build failed"}
$dest=Join-Path ([Environment]::GetFolderPath('LocalApplicationData')) 'Programs\Emancipated'
$exe=Join-Path $dest 'Emancipated.exe'
if (Get-Process -Name 'Emancipated' -ErrorAction SilentlyContinue | Where-Object Path -eq $exe) {
    # Preserve any private session running in the previous release.
    $exe=Join-Path $dest 'Emancipated-1.1.exe'
}
if (Get-Process -Name 'Emancipated-1.1' -ErrorAction SilentlyContinue | Where-Object Path -eq $exe) {throw "Close the updated build before reinstalling."}
foreach ($dir in 'runtime\whisper','runtime\voice','models') { [void](New-Item -ItemType Directory -Force -Path (Join-Path $dest $dir)) }
foreach ($asset in $assets) {
    $file=$asset.Name
    if ($file.StartsWith('native/')) { continue }
    $target=Join-Path $dest $file
    if ($file.EndsWith('.gguf')) {
        if (Test-Path -LiteralPath $target) {
            if ((Get-FileHash -LiteralPath $target).Hash -eq $asset.Value) { continue }
            throw "Unexpected model at $target. Move it aside before reinstalling."
        }
        # Save disk space on NTFS. Removing the project later leaves the installed link intact.
        try {
            [void](New-Item -ItemType HardLink -Path $target -Target (Resolve-Path $file).Path)
            continue
        } catch { Write-Output "Using independent file copy for $file" }
    }
    if ((Test-Path -LiteralPath $target) -and (Get-FileHash -LiteralPath $target).Hash -eq $asset.Value) {continue}
    Copy-Item -LiteralPath $file -Destination $target -Force
}
Copy-Item -LiteralPath 'fonts/inter-OFL.txt','fonts/archivo-OFL.txt' -Destination $dest -Force
Copy-Item -LiteralPath 'target\release\emancipated.exe' -Destination $exe -Force
$cli=Join-Path $dest 'emancipated-cli.exe'
try { Copy-Item -LiteralPath 'target\release\emancipated-cli.exe' -Destination $cli -Force }
catch {
    # Windows can rename a running program. Its session continues from the old file.
    Move-Item -LiteralPath $cli -Destination (Join-Path $dest "emancipated-cli-old-$(Get-Date -Format yyyyMMddHHmmss).exe")
    Copy-Item -LiteralPath 'target\release\emancipated-cli.exe' -Destination $cli
}
$shell=New-Object -ComObject WScript.Shell
foreach ($folder in 'DesktopDirectory','Programs') {
    $path=Join-Path ([Environment]::GetFolderPath($folder)) 'Emancipated.lnk'
    $link=$shell.CreateShortcut($path)
    $link.TargetPath=$exe
    $link.WorkingDirectory=$dest
    $link.IconLocation="$exe,0"
    $link.Description='Emancipated - local AI chat'
    $link.Save()
    Write-Output $path
}
# Ask Explorer to reload changed icons.
ie4uinit.exe -show
Write-Output "Installed $exe"

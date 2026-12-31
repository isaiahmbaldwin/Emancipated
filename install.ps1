# Installs Emancipated for the current Windows user. Setup.cmd runs this.
param([switch]$Prepared,[ValidateSet('all','one','none')][string]$Models='all')
$ErrorActionPreference='Stop'
Set-Location $PSScriptRoot
# A release has the finished programs in app. Otherwise they are built here.
$built='app'
if (!(Test-Path 'app\emancipated.exe')) {
    $built='target\release'
    if (!(Get-Command cargo -ErrorAction SilentlyContinue)) {
        throw 'This is the source code. Download Emancipated.zip from the Releases page on GitHub, or install Rust and Visual Studio C++ Build Tools to build it.'
    }
}
if (!$Prepared) {
    $need=@{all=38GB;one=9GB;none=3GB}[$Models]
    if (!(Test-Path 'models\qwen3-8b.gguf') -and (Get-Item .).PSDrive.Free -lt $need) {throw "Setup needs about $($need/1GB) GB of free space on this drive."}
    & "$PSScriptRoot\prepare.ps1" -Models $Models
}
# Models that were left out can be installed later in the app.
$assets=(Get-Content -Raw assets.json | ConvertFrom-Json).PSObject.Properties | Where-Object { $_.Name -notmatch '\.(gguf|bin)$' -or (Test-Path $_.Name) }
if ($Prepared) {
    foreach ($asset in $assets) {
        if ((Get-FileHash -LiteralPath $asset.Name).Hash -ne $asset.Value) {throw "Invalid asset $($asset.Name)"}
    }
}
if ($built -ne 'app') {
    if ($Prepared) { cargo build --release --locked --offline } else { cargo build --release --locked }
    if ($LASTEXITCODE -ne 0) {throw "Rust build failed"}
}
# The C++ runtime from Microsoft, which many PCs already have.
if ('msvcp140.dll','vcruntime140_1.dll','vcomp140.dll' | Where-Object { !(Test-Path "$env:SystemRoot\System32\$_") }) {
    Write-Output 'Installing the Microsoft Visual C++ runtime. Windows will ask for permission.'
    $redist=Join-Path $PSScriptRoot 'packages\vc_redist.x64.exe'
    curl.exe --fail --silent --show-error --location --proto '=https' --retry 3 -o $redist 'https://aka.ms/vs/17/release/vc_redist.x64.exe'
    $signed=Get-AuthenticodeSignature $redist
    if ($signed.Status -ne 'Valid' -or $signed.SignerCertificate.Subject -notmatch 'O=Microsoft Corporation') {throw 'The Visual C++ runtime download is not signed by Microsoft.'}
    # 3010 means installed, restart later. 1638 means a newer one is there.
    if ((Start-Process $redist -ArgumentList '/install','/passive','/norestart' -Wait -PassThru).ExitCode -notin 0,1638,3010) {throw 'The Visual C++ runtime was not installed.'}
}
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
    if ($file -match '\.(gguf|bin)$') {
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
if ((Test-Path 'models\kokoro') -and !(Test-Path (Join-Path $dest 'models\kokoro'))) { Copy-Item 'models\kokoro' (Join-Path $dest 'models') -Recurse }
$studioDir=Join-Path $dest 'studio'
[void](New-Item -ItemType Directory -Force -Path $studioDir)
Copy-Item -LiteralPath 'studio/studio.py','studio/weights.json','studio/runtime.json','studio/prepare-runtime.ps1' -Destination $studioDir -Force
Copy-Item -LiteralPath 'fonts/inter-OFL.txt' ,'fonts/archivo-OFL.txt' -Destination $dest -Force
Copy-Item -LiteralPath "$built\emancipated.exe" -Destination $exe -Force
$cli=Join-Path $dest 'emancipated-cli.exe'
try { Copy-Item -LiteralPath "$built\emancipated-cli.exe" -Destination $cli -Force }
catch {
    # Windows can rename a running program. Its session continues from the old file.
    Move-Item -LiteralPath $cli -Destination (Join-Path $dest "emancipated-cli-old-$(Get-Date -Format yyyyMMddHHmmss).exe")
    Copy-Item -LiteralPath "$built\emancipated-cli.exe" -Destination $cli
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

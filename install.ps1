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
# Release builds carry the signed app-local Microsoft release DLLs.
$dest=Join-Path ([Environment]::GetFolderPath('LocalApplicationData')) 'Programs\Emancipated'
$exe=Join-Path $dest 'Emancipated.exe'
# Files an earlier update replaced while they were in use.
Get-ChildItem -LiteralPath $dest -Recurse -File -Filter '*.old-*' -ErrorAction SilentlyContinue | Remove-Item -ErrorAction SilentlyContinue
function Install-File($from,$to) {
    try { Copy-Item -LiteralPath $from -Destination $to -Force }
    catch {
        # Windows can rename a file in use. A running session continues from the old one.
        if (!(Test-Path -LiteralPath $to)) { throw }
        Move-Item -LiteralPath $to -Destination "$to.old-$([Guid]::NewGuid().ToString('N'))"
        Copy-Item -LiteralPath $from -Destination $to
    }
}
foreach ($dir in 'runtime\whisper','runtime\voice','models') { [void](New-Item -ItemType Directory -Force -Path (Join-Path $dest $dir)) }
if ($built -eq 'app') {
    foreach ($file in Get-ChildItem -LiteralPath $built -Filter '*.dll' -File) {
        $sig=Get-AuthenticodeSignature -LiteralPath $file.FullName
        if ($sig.Status -ne 'Valid' -or $sig.SignerCertificate.Subject -notmatch 'O=Microsoft Corporation') {throw "Invalid app-local runtime signature: $file"}
        foreach ($sub in '.','runtime','runtime\voice','runtime\whisper') {
            $target=Join-Path (Join-Path $dest $sub) $file.Name
            if ((Test-Path $target) -and (Get-FileHash $target).Hash -eq (Get-FileHash $file.FullName).Hash){continue}
            Install-File $file.FullName $target
        }
    }
}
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
    Install-File $file $target
}
if ((Test-Path 'models\kokoro') -and !(Test-Path (Join-Path $dest 'models\kokoro'))) { Copy-Item 'models\kokoro' (Join-Path $dest 'models') -Recurse }
$studioDir=Join-Path $dest 'studio'
[void](New-Item -ItemType Directory -Force -Path $studioDir)
Copy-Item -LiteralPath 'studio/studio.py','studio/weights.json','studio/runtime.json','studio/prepare-runtime.ps1' -Destination $studioDir -Force
Copy-Item -LiteralPath 'fonts/inter-OFL.txt' ,'fonts/archivo-OFL.txt','fonts/lucide-LICENSE.txt' -Destination $dest -Force
Install-File "$built\emancipated.exe" $exe
Install-File "$built\emancipated-cli.exe" (Join-Path $dest 'emancipated-cli.exe')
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

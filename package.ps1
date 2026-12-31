# Release packaging, after cargo build --release --locked in a licensed Visual Studio environment.
param([string]$Output='dist\packages')
$ErrorActionPreference='Stop'
Set-Location $PSScriptRoot
$dest=(New-Item -ItemType Directory -Path $Output -Force).FullName
$stage=Join-Path $dest 'Emancipated'
if(Test-Path $stage){throw 'Choose an unused output directory'}
$app=New-Item -ItemType Directory -Path "$stage\app" -Force
Copy-Item -LiteralPath target/release/emancipated.exe,target/release/emancipated-cli.exe -Destination $app
Copy-Item -LiteralPath Setup.cmd,install.ps1,prepare.ps1,assets.json,LICENSE,README.md,fonts -Destination $stage -Recurse
$studio=New-Item -ItemType Directory -Path "$stage\studio"
Copy-Item -LiteralPath studio/studio.py,studio/prepare-runtime.ps1,studio/runtime.json,studio/weights.json -Destination $studio
# Only the release runtime folders on Microsoft's redistribution list.
$vswhere=Join-Path ([Environment]::GetFolderPath('ProgramFilesX86')) 'Microsoft Visual Studio\Installer\vswhere.exe'
$install=& $vswhere -latest -products '*' -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
if(!$install){throw 'Visual Studio release redistributables required on the build machine'}
# VC143 comes with Visual Studio 2022 and VC145 with 2026.
$vc=Get-ChildItem "$install\VC\Redist\MSVC\*\x64\Microsoft.VC14?.CRT\msvcp140.dll"|Sort-Object FullName -Descending|Select-Object -First 1
foreach($folder in $vc.Directory.Name,($vc.Directory.Name -replace 'CRT$','OpenMP')){
    $files=Get-ChildItem -LiteralPath (Join-Path $vc.Directory.Parent.FullName $folder) -File -Filter '*.dll'
    if(!$files){throw "Missing $folder"}
    foreach($file in $files){
        $sig=Get-AuthenticodeSignature -LiteralPath $file.FullName
        if($sig.Status -ne 'Valid' -or $sig.SignerCertificate.Subject -notmatch 'O=Microsoft Corporation'){throw "Unexpected signature on $file"}
        Copy-Item -LiteralPath $file.FullName -Destination $app
    }
}
$packages=(& cargo metadata --offline --format-version 1 --locked --filter-platform x86_64-pc-windows-msvc|ConvertFrom-Json).packages
if($LASTEXITCODE -or !$packages){throw 'Missing crate metadata'}
@(
 'Microsoft Visual C++ release CRT and OpenMP DLLs, copyright Microsoft Corporation.'
 'https://learn.microsoft.com/en-us/visualstudio/releases/2022/redistribution'
 'Lucide 0.468.0 licenses in fonts/lucide-LICENSE.txt. Optional media dependencies retain their licenses in the private packages directory.'
 foreach($pkg in ($packages|Where-Object source|Sort-Object name,version)){
    "===== $($pkg.name) $($pkg.version) ($($pkg.license))"
    Get-ChildItem (Split-Path $pkg.manifest_path) -File | Where-Object Name -match '^(LICEN[SC]E|COPYING|NOTICE)' | Sort-Object Name | Get-Content
 }
) | Set-Content -Encoding utf8 "$stage\THIRD-PARTY-LICENSES.txt"
Add-Type -AssemblyName System.IO.Compression.FileSystem
$zip=Join-Path $dest 'Emancipated.zip'
$out=Join-Path $dest 'Emancipated-Setup.exe'
$archive=[IO.Compression.ZipFile]::Open($zip,'Create')
try{
    foreach($file in (Get-ChildItem -LiteralPath $stage -Recurse -File|Sort-Object FullName)){
        $name=$file.FullName.Substring($dest.Length+1).Replace('\','/')
        $entry=$archive.CreateEntry($name)
        $entry.LastWriteTime=[DateTimeOffset]::Parse('2020-01-01T00:00:00Z')
        $stream=$entry.Open()
        try{
            $source=[IO.File]::OpenRead($file.FullName)
            try{$source.CopyTo($stream)}finally{$source.Dispose()}
        }finally{$stream.Dispose()}
    }
}finally{$archive.Dispose()}
$combined=[IO.File]::Open($out,'CreateNew','Write')
try{
    foreach($name in (Resolve-Path 'target/release/emancipated-setup.exe').Path,$zip){
        $src=[IO.File]::OpenRead($name)
        try{$src.CopyTo($combined)}finally{$src.Dispose()}
    }
}finally{$combined.Dispose()}
$entries=& "$env:SystemRoot\System32\tar.exe" -tf $out
if($LASTEXITCODE -or 'Emancipated/Setup.cmd' -notin $entries -or 'Emancipated/studio/runtime.json' -notin $entries){throw 'Setup archive check failed'}
Get-FileHash -LiteralPath $zip,$out

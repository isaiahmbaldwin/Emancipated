# Packaging runs locally on a licensed VS 2022 x64 build host, after assemble and release build.
param([Parameter(Mandatory)][string]$Runtime)
$ErrorActionPreference='Stop'
Set-Location (Split-Path $PSScriptRoot)
$dest=Join-Path (Resolve-Path dist) 'ChatStudio-1.2.0-rc.1-staged'
if(Test-Path $dest){throw 'Use a fresh destination'}
$stage=New-Item -ItemType Directory -Path "$dest\payload" -Force
function Copy-Payload([string]$From,[string]$Name){
    $path=Join-Path $stage.FullName $Name
    [void](New-Item -ItemType Directory -Force -Path (Split-Path $path))
    Copy-Item -LiteralPath $From -Destination $path
}
Copy-Payload target/isolated/release/emancipated-chat.exe Emancipated-Chat.exe
Copy-Payload LICENSE LICENSE.txt
Copy-Payload bounded/README.md README.md
foreach($n in 'studio.py','weights.json','runtime.json','prepare-runtime.ps1'){
    Copy-Payload "target/chat-studio/studio/$n" "studio/$n"
}
foreach($n in 'archivo-OFL.txt','inter-OFL.txt','lucide-LICENSE.txt'){Copy-Payload "fonts/$n" "licenses/$n"}
$assets=Get-Content assets.json -Raw|ConvertFrom-Json -AsHashtable
foreach($name in 'ggml-base.dll','ggml-cpu-haswell.dll','ggml-cpu-x64.dll','ggml.dll','libomp.dll','llama.dll','llama-LICENSE','LICENSE-LLVM-OpenMP','whisper/LICENSE','whisper/ggml-base.dll','whisper/ggml-cpu-haswell.dll','whisper/ggml-cpu-x64.dll','whisper/ggml.dll','whisper/whisper-cli.exe','whisper/whisper.dll'){
    $src=Join-Path $Runtime $name
    if((Get-FileHash -LiteralPath $src).Hash -ne $assets["runtime/$name"]){throw "Unexpected digest $name"}
    Copy-Payload $src "runtime/$name"
}
$vswhere=Join-Path ([Environment]::GetFolderPath('ProgramFilesX86')) 'Microsoft Visual Studio\Installer\vswhere.exe'
$vs=& $vswhere -latest -products '*' -version '[17.0,18.0)' -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
if(!$vs){throw 'VS 2022 required'}
$vc=Get-ChildItem "$vs\VC\Redist\MSVC\*\x64\Microsoft.VC143.CRT\msvcp140.dll"|Sort-Object FullName -Descending|Select-Object -First 1
foreach($name in 'msvcp140.dll','msvcp140_1.dll','msvcp140_2.dll','msvcp140_atomic_wait.dll','msvcp140_codecvt_ids.dll','vcruntime140.dll','vcruntime140_1.dll','vcomp140.dll','concrt140.dll'){
    $sub=if($name -eq 'vcomp140.dll'){'Microsoft.VC143.OpenMP'}else{'Microsoft.VC143.CRT'}
    $src=Join-Path $vc.Directory.Parent.FullName "$sub\$name"
    $sig=Get-AuthenticodeSignature -FilePath $src
    if($sig.Status -ne 'Valid' -or $sig.SignerCertificate.Subject -notmatch 'O=Microsoft Corporation'){throw "Signature mismatch $name"}
    foreach($subdir in '.','runtime','runtime/whisper'){Copy-Payload $src "$subdir/$name"}
}
$packages=(& cargo metadata --manifest-path target/chat-studio/Cargo.toml --offline --format-version 1 --locked --filter-platform x86_64-pc-windows-msvc|ConvertFrom-Json).packages
if($LASTEXITCODE -or !$packages){throw 'Cannot collect licenses'}
@(
 'Visual C++ 2022 x64 release CRT and OpenMP DLLs copyright Microsoft Corporation.'
 'https://learn.microsoft.com/en-us/visualstudio/releases/2022/redistribution'
 foreach($pkg in ($packages|Where-Object source|Sort-Object name,version)){
    "===== $($pkg.name) $($pkg.version) ($($pkg.license))"
    Get-ChildItem (Split-Path $pkg.manifest_path) -File|Where-Object Name -match '^(LICEN[SC]E|COPYING|NOTICE)'|Sort-Object Name|Get-Content
 }
) | Set-Content -Encoding utf8 "$stage/licenses/dependencies.txt"
$entries=@(Get-ChildItem -LiteralPath $stage.FullName -Recurse -File|Sort-Object FullName)
@(
 'static FILES:&[(&str,&[u8])]=&['
 foreach($file in $entries){
    $rel=$file.FullName.Substring($stage.FullName.Length+1).Replace('\','/')
    if($rel -notmatch '^[\w./-]+$' -or $rel -match '\.\.|cli\.exe$' -and $rel -ne 'runtime/whisper/whisper-cli.exe'){throw 'Unexpected payload name'}
    '("'+$rel+'", include_bytes!("payload/'+$rel+'")),'
 }
 '];'
 Get-Content bounded/setup.rs
) | Set-Content -Encoding utf8 "$dest/installer.rs"
$entries|ForEach-Object { (Get-FileHash -LiteralPath $_.FullName).Hash+'  '+$_.FullName.Substring($stage.FullName.Length+1) }|Set-Content "$dest/manifest.sha256"
$setup="$dest/Emancipated-Chat-Studio-1.2.0-rc.1-Setup.exe"
rustc --remap-path-prefix "$env:USERPROFILE=/builder" --remap-path-prefix "$dest=/package" --edition=2024 -C opt-level=1 -C strip=symbols -C target-feature=+crt-static "$dest/installer.rs" -o $setup
if($LASTEXITCODE){throw 'Installer build failed'}
python -X utf8 bounded/scan.py $dest
if($LASTEXITCODE){throw 'Package verification failed'}

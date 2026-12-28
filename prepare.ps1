# Downloads the runtimes and models and checks each against its known SHA-256.
param([switch]$ModelsOnly,[ValidateSet('all','one','none')][string]$Models='all')
$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot
foreach ($dir in 'packages','models','runtime\whisper','runtime\voice','packages\sherpa','native\include') { [void](New-Item -Force -ItemType Directory $dir) }
# Older versions of Windows cannot unpack the voice files, and hang on them.
if ((& "$env:SystemRoot\System32\tar.exe" --version) -notmatch 'bz2lib') { throw 'Emancipated needs Windows 11 with current updates. Run Windows Update, then setup again.' }
$ProgressPreference='SilentlyContinue' # Windows PowerShell unpacks many times slower with it on.
function Get-VerifiedFile($path,$hash,$url) {
    if (!(Test-Path $path)) {
        Write-Host "Downloading $path"
        # Continues a download that was cut off.
        curl.exe --fail --progress-bar --show-error --location --proto '=https' --retry 5 --continue-at - -o "$path.part" $url
        $code=$LASTEXITCODE
        if (!(Test-Path "$path.part")) { throw "Download failed for $path. Check your connection and run setup again." }
        if ((Get-FileHash "$path.part").Hash -ne $hash) {
            # 22 is a refused request, such as continuing past the end of a bad file.
            if ($code -in 0,22) { Remove-Item -LiteralPath "$path.part" }
            throw "Download failed for $path. Run setup again to continue."
        }
        Move-Item -LiteralPath "$path.part" -Destination $path
    } elseif ((Get-FileHash $path).Hash -ne $hash) {throw "Digest mismatch for $path"}
    Write-Output "Verified $path"
}
$assets = (Get-Content -Raw assets.json | ConvertFrom-Json).PSObject.Properties
if (!$ModelsOnly) {
$tag='b13735'
$base="https://github.com/ggml-org/llama.cpp/releases/download/$tag"
Get-VerifiedFile 'packages\llama.zip' 'c281053887c23a52b7b9e6e637b545e6d866de7eebd1f3d1c8ab54eaa9da48ad' "$base/llama-$tag-bin-win-cuda-13.5-x64.zip"
Get-VerifiedFile 'packages\cuda.zip' 'c2bf4cc202bfbaaa7a0b75f5082457c3811326947bb216059b72839d844e9cba' "$base/cudart-llama-bin-win-cuda-13.5-x64.zip"
$whisper='b5907'
Get-VerifiedFile 'packages\whisper.zip' 'ecca07b277d943e9b9f4712856a144b857271a6b333104e511e1988e80db582b' "https://github.com/ggml-org/whisper.cpp/releases/download/$whisper/whisper-bin-x64.zip"
# A separate folder: whisper.cpp has its own build of the ggml libraries.
Expand-Archive -Force 'packages\whisper.zip' 'packages\whisper'
Get-ChildItem packages\whisper\Release -File | Where-Object Name -match '^(whisper-cli\.exe|whisper\.dll|ggml(-base|-cpu-haswell|-cpu-x64)?\.dll)$' | Copy-Item -Destination runtime\whisper -Force
curl.exe -fsSL --retry 3 "https://raw.githubusercontent.com/ggml-org/whisper.cpp/$whisper/LICENSE" -o runtime\whisper\LICENSE
if ($LASTEXITCODE -ne 0) {throw "Missing whisper LICENSE"}
$sherpa='v2.0.4'
Get-VerifiedFile 'packages\sherpa.tar.bz2' '895a0160132486804490370626028fc97eac9c2fa3fcf6284b838ebbe4d15050' "https://github.com/k2-fsa/sherpa-onnx/releases/download/$sherpa/sherpa-onnx-$sherpa-win-x64-shared-MT-Release-lib.tar.bz2"
& "$env:SystemRoot\System32\tar.exe" -xf 'packages\sherpa.tar.bz2' -C 'packages\sherpa' --strip-components 1
if ($LASTEXITCODE -ne 0) {throw 'Could not unpack sherpa-onnx'}
Copy-Item 'packages\sherpa\lib\onnxruntime.dll','packages\sherpa\lib\sherpa-onnx-c-api.dll' -Destination runtime\voice -Force
$raw='https://raw.githubusercontent.com'
foreach ($file in @("$raw/k2-fsa/sherpa-onnx/$sherpa/sherpa-onnx/c-api/c-api.h",'native\include\sherpa-c-api.h'),@("$raw/k2-fsa/sherpa-onnx/$sherpa/LICENSE",'runtime\voice\LICENSE'),@("$raw/microsoft/onnxruntime/v1.28.2/LICENSE",'runtime\voice\onnxruntime-LICENSE')) {
    curl.exe -fsSL --retry 3 $file[0] -o $file[1]
    if ($LASTEXITCODE -ne 0) {throw "Missing $($file[1])"}
}
foreach ($name in 'llama','cuda') { Expand-Archive -Force "packages\$name.zip" 'packages\lib' }
Get-ChildItem packages\lib -File -Recurse | Where-Object Name -match '^(ggml(-base|-cpu-haswell|-cpu-x64|-cuda)?|llama|libomp|cudart.*|cublas.*|nvJitLink.*)\.dll$|^LICENSE' | Copy-Item -Destination runtime -Force
foreach ($file in 'include/llama.h','ggml/include/ggml.h','ggml/include/ggml-cpu.h','ggml/include/ggml-backend.h','ggml/include/ggml-opt.h','ggml/include/ggml-alloc.h','ggml/include/gguf.h','LICENSE') {
    $dest=if ($file -eq 'LICENSE') { 'runtime\llama-LICENSE' } else { 'native\include\'+(Split-Path $file -Leaf) }
    curl.exe -fsSL --retry 3 "https://raw.githubusercontent.com/ggml-org/llama.cpp/$tag/$file" -o $dest
    if ($LASTEXITCODE -ne 0) {throw "Missing $file"}
}
}
foreach ($asset in $assets) {
    $path=$asset.Name
    $hash=$asset.Value
    # An update uses the models that are already installed.
    $have=Join-Path $env:LOCALAPPDATA "Programs\Emancipated\$path"
    if ($path -match '\.(gguf|bin)$' -and (Test-Path $have) -and !(Test-Path $path)) { try { [void](New-Item -ItemType HardLink -Path $path -Target $have) } catch { Copy-Item -LiteralPath $have -Destination $path } }
    if ($path -eq 'models/ggml-base.en.bin') {
        if ($Models -ne 'none') {Get-VerifiedFile $path $hash 'https://huggingface.co/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1/ggml-base.en.bin'}
    } elseif ($path.StartsWith('models/')) {
        if ($path.EndsWith('.gguf') -and ($Models -eq 'none' -or ($Models -eq 'one' -and $path -ne 'models/qwen3-8b.gguf'))) {continue}
        $local="$HOME\.ollama\models\blobs\sha256-$hash"
        $family=switch -Wildcard ($path) {
            'models/foundation-sec-8b-abliterated.gguf' { 'huihui_ai/foundation-sec-abliterated'; break }
            'models/qwen2.5-coder-7b-abliterated.gguf' { 'huihui_ai/qwen2.5-coder-abliterate'; break }
            'models/qwen3-8b-abliterated.gguf' { 'huihui_ai/qwen3-abliterated'; break }
            'models/phi4-*' { 'library/phi4-mini' }
            'models/qwen3-*' { 'library/qwen3' }
            'models/qwen2.5-coder-*' { 'library/qwen2.5-coder' }
            'models/smollm2-*' { 'library/smollm2' }
            default { throw "Unknown model family $path" }
        }
        if ((Test-Path $local) -and !(Test-Path $path)) {Copy-Item -LiteralPath $local -Destination $path}
        Get-VerifiedFile $path $hash "https://registry.ollama.ai/v2/$family/blobs/sha256:$hash"
    } elseif (!$ModelsOnly -and (Get-FileHash -LiteralPath $path).Hash -ne $hash) {throw "Invalid asset $path"}
}
# The voices for calls, unpacked the way the app does it.
if ($Models -ne 'none' -and !(Test-Path 'models\kokoro\model.onnx') -and !(Test-Path "$env:LOCALAPPDATA\Programs\Emancipated\models\kokoro\model.onnx")) {
    Get-VerifiedFile 'packages\kokoro.tar.bz2' '554078e536e7f426be00f3bda601307dbc26b3baa3607af962abe61fe167c25c' 'https://github.com/k2-fsa/sherpa-onnx/releases/download/tts-models/kokoro-multi-lang-v1_0.tar.bz2'
    [void](New-Item -Force -ItemType Directory 'models\kokoro.part')
    & "$env:SystemRoot\System32\tar.exe" --strip-components 1 --exclude '*-zh.*' --exclude '*/dict' --exclude '*/espeak-ng-data' -xf 'packages\kokoro.tar.bz2' -C 'models\kokoro.part'
    if ($LASTEXITCODE -ne 0) {throw 'Could not unpack the voices'}
    Move-Item 'models\kokoro.part' 'models\kokoro'
}

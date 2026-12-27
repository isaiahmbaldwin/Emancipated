param([switch]$ModelsOnly)
$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot
foreach ($dir in 'packages','models','runtime','native\include') { [void](New-Item -Force -ItemType Directory $dir) }
function Get-VerifiedFile($path,$hash,$url) {
    if (!(Test-Path $path)) {
        curl.exe --fail --silent --show-error --location --proto '=https' --retry 3 -o "$path.part" $url
        if ($LASTEXITCODE -ne 0) { throw "Download failed for $path" }
        if ((Get-FileHash "$path.part").Hash -ne $hash) {throw "Digest mismatch for $path"}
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
    if ($path.StartsWith('models/')) {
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

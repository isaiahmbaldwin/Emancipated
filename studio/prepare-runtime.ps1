# Run manually, outside the app. No model files or account are needed.
$ErrorActionPreference='Stop'
$root=Join-Path $env:LOCALAPPDATA 'Emancipated\Media'
$venv=Join-Path $root env
if ((Get-PSDrive -Name ([IO.Path]::GetPathRoot($root).Substring(0,1))).Free -lt 12GB) { throw 'Allow 12 GiB free for the Python environment and installation overhead.' }
python -I -m venv $venv
if ($LASTEXITCODE) {throw 'Requires Python 3.12 x64 with Tk.'}
$py=Join-Path $venv 'Scripts\python.exe'
& $py -I -m pip install --no-cache-dir --only-binary=:all: torch==2.8.0 torchvision==0.23.0 --index-url https://download.pytorch.org/whl/cu128
if ($LASTEXITCODE) {throw 'PyTorch setup failed'}
& $py -I -m pip install --no-cache-dir --only-binary=:all: diffusers==0.35.2 transformers==4.57.6 accelerate==1.12.0 safetensors==0.7.0 pillow==12.2.0
if ($LASTEXITCODE) {throw 'Diffusers setup failed'}
& $py -I -c 'import tkinter, torch; from diffusers import AnimateDiffPipeline, AnimateDiffVideoToVideoPipeline, AutoPipelineForImage2Image; print(torch.__version__)'
if ($LASTEXITCODE) {throw 'Runtime verification failed'}
(Get-ChildItem -LiteralPath $venv -File -Recurse | Measure-Object Length -Sum).Sum

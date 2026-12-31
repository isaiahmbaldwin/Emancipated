# Bootstrap only the private interpreter. Rust starts the dependency worker next.
$ErrorActionPreference='Stop'
$ProgressPreference='SilentlyContinue'
$root=Join-Path $env:LOCALAPPDATA 'Emancipated\Media'
$dest=Join-Path $root 'python'
try {
    if (![Environment]::Is64BitOperatingSystem) {throw 'Requires Windows x64'}
    [void](New-Item -ItemType Directory -Force -Path $root)
    if ((Get-PSDrive -Name ([IO.Path]::GetPathRoot($root).Substring(0,1))).Free -lt 16GB){throw 'Insufficient storage'}
    $lock=[IO.File]::Open((Join-Path $root 'bootstrap.lock'),'OpenOrCreate','ReadWrite','None')
    if (!(Test-Path -LiteralPath (Join-Path $dest 'python.exe'))) {
        '{"kind":"progress","text":"Downloading private Python 3.12.10 (11.1 MB)"}'
        $zip=Join-Path $root 'python312.zip'
        $url='https://www.python.org/ftp/python/3.12.10/python-3.12.10-embed-amd64.zip'
        Invoke-WebRequest -UseBasicParsing -Uri $url -OutFile $zip -TimeoutSec 90
        if ((Get-FileHash -LiteralPath $zip).Hash -ne '4acbed6dd1c744b0376e3b1cf57ce906f9dc9e95e68824584c8099a63025a3c3'){throw 'Digest mismatch'}
        $stage=Join-Path $root 'python.staging'
        Expand-Archive -LiteralPath $zip -DestinationPath $stage -Force
        [void](New-Item -ItemType Directory -Force -Path (Join-Path $stage 'packages'))
        Set-Content -LiteralPath (Join-Path $stage 'python312._pth') -Encoding Ascii -Value @('python312.zip','.','packages')
        Move-Item -LiteralPath $stage -Destination $dest
        Remove-Item -LiteralPath $zip
    }
    '{"kind":"done","text":"Private Python ready"}'
} catch {
    '{"kind":"error","text":"Private runtime setup failed. Check Windows x64, network, file permissions and 16 GiB of free storage."}'
    exit 1
} finally {
    if ($lock){$lock.Dispose()}
}

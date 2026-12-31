# Bootstrap the app-local interpreter. Only bounded, non-sensitive status crosses stdout.
$ErrorActionPreference='Stop'
$ProgressPreference='SilentlyContinue'
$root=Join-Path $env:LOCALAPPDATA 'Emancipated\Media'
$dest=Join-Path $root 'python'
$expected='4acbed6dd1c744b0376e3b1cf57ce906f9dc9e95e68824584c8099a63025a3c3'
function Test-StudioArchive([string]$path){
    if(![IO.File]::Exists($path) -or ([IO.FileInfo]$path).Length -ne 11133606){return $false}
    $sha=[Security.Cryptography.SHA256]::Create()
    $reader=[IO.File]::OpenRead($path)
    try {return [BitConverter]::ToString($sha.ComputeHash($reader)).Replace('-','') -eq $expected}
    finally {$reader.Dispose();$sha.Dispose()}
}
$reason='Cannot create local runtime folder. Check write permission.'
try {
    if (![Environment]::Is64BitOperatingSystem){$reason='Windows x64 is required.';throw 'x64'}
    [void][IO.Directory]::CreateDirectory($root)
    $reason='Another setup is running. Close it and retry.'
    $lock=[IO.File]::Open((Join-Path $root 'bootstrap.lock'),'OpenOrCreate','ReadWrite','None')
    if (![IO.File]::Exists((Join-Path $dest 'python.exe'))) {
        $reason='Allow 16 GiB free on the profile drive, then retry.'
        if ([IO.DriveInfo]::new([IO.Path]::GetPathRoot($root)).AvailableFreeSpace -lt 16GB){throw 'space'}
        $zip=Join-Path $root 'python312.zip'
        '{"kind":"progress","text":"Step 1/3 - Checking the private Python archive"}'
        if (!(Test-StudioArchive $zip)) {
            $reason='Cannot download Python from python.org. Check the connection and retry.'
            '{"kind":"progress","text":"Step 1/3 - Downloading private Python 3.12.10 (11.1 MB)"}'
            $url='https://www.python.org/ftp/python/3.12.10/python-3.12.10-embed-amd64.zip'
            $req=[Net.HttpWebRequest]::Create($url)
            $req.Timeout=90000
            $req.ReadWriteTimeout=90000
            $req.AllowAutoRedirect=$false
            $response=$req.GetResponse()
            try {
                if ($response.StatusCode -ne 200){throw 'source'}
                $inputStream=$response.GetResponseStream()
                $outputStream=[IO.File]::Create($zip)
                try {
                    $chunk=[byte[]]::new(131072)
                    $total=0
                    while (($count=$inputStream.Read($chunk,0,$chunk.Length)) -gt 0){
                        $total+=$count
                        if ($total -gt 11133606){throw 'oversize'}
                        $outputStream.Write($chunk,0,$count)
                    }
                } finally {$outputStream.Dispose();$inputStream.Dispose()}
            } finally {$response.Dispose()}
            $reason='Python download did not match the expected SHA-256. Retry to download again.'
            if (!(Test-StudioArchive $zip)){throw 'digest'}
        }
        $reason='Cannot unpack verified Python. Check folder access and available storage.'
        '{"kind":"progress","text":"Step 1/3 - Verified SHA-256. Unpacking private Python"}'
        [void][Reflection.Assembly]::LoadWithPartialName('System.IO.Compression.FileSystem')
        $stage=Join-Path $root ('python.staging-'+[Guid]::NewGuid().ToString('N'))
        [IO.Compression.ZipFile]::ExtractToDirectory($zip,$stage)
        [void][IO.Directory]::CreateDirectory((Join-Path $stage 'packages'))
        [IO.File]::WriteAllLines((Join-Path $stage 'python312._pth'),[string[]]@('python312.zip','.','packages'),[Text.Encoding]::ASCII)
        [IO.Directory]::Move($stage,$dest)
        [IO.File]::Delete($zip)
    }
    '{"kind":"done","text":"Private Python ready"}'
} catch {
    [Console]::WriteLine('{"kind":"error","text":"'+$reason+'"}')
    exit 1
} finally {if($lock){$lock.Dispose()}}

"""One bounded operation per native Studio request over inherited pipes."""
import os, sys, json, hashlib, shutil, threading, io, subprocess, urllib.request
from pathlib import Path
import ctypes

HERE = Path(__file__).resolve().parent
ROOT = Path(os.environ['LOCALAPPDATA']) / 'Emancipated' / 'Media'
CAT = json.loads((HERE / 'weights.json').read_text())
NAMES = ['SD 1.5', 'AnimateDiff Lightning', 'SD Turbo', 'AnimateDiff Lightning 2-step']
LICENSE = ['CreativeML Open RAIL-M', 'CreativeML Open RAIL-M', 'Stability AI · research / non-commercial', 'CreativeML Open RAIL-M']
RUNTIME = ROOT / 'env' / 'Scripts' / 'python.exe'
os.environ.update(HF_HUB_OFFLINE='1', TRANSFORMERS_OFFLINE='1', HF_HUB_DISABLE_TELEMETRY='1',
                  HF_HUB_DISABLE_IMPLICIT_TOKEN='1', TOKENIZERS_PARALLELISM='false')
MB = 10**6

MOTION = {1: 4, 3: 2}

def deps(index):
    return [0, index] if index in MOTION else [index]

def folder(i):
    return ROOT / (CAT[i]['revision'] + ('-2step' if i == 3 else ''))

def files(index):
    for i in deps(index):
        for name, (size, sha) in CAT[i]['files'].items():
            yield i, name, size, sha

def check(cancel):
    if cancel.is_set():
        raise InterruptedError('Cancelled')

def transfer(reader, output, size, sha, cancel, advance):
    digest = hashlib.sha256()
    total = 0
    while True:
        check(cancel)
        chunk = reader.read(1024*1024)
        if not chunk:
            break
        total += len(chunk)
        if total > size:
            raise ValueError('Excess bytes')
        digest.update(chunk)
        if output:
            output.write(chunk)
        advance(len(chunk))
    if total != size or digest.hexdigest() != sha:
        raise ValueError('Size or checksum mismatch')

class SecureRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        if not newurl.startswith('https://'):
            raise ValueError('Insecure redirect')
        return super().redirect_request(req, fp, code, msg, headers, newurl)

def prepare(index, download, cancel, status):
    entries = list(files(index))
    total = sum(f[2] for f in entries)
    need = sum(n for i,p,n,_ in entries if not (folder(i)/p).exists())
    ROOT.mkdir(parents=True, exist_ok=True)
    if download and shutil.disk_usage(ROOT).free < need + 512*MB:
        raise ValueError('Insufficient disk space')
    done = 0
    def advance(n):
        nonlocal done
        done += n
        status(f'Model files   {done/total:.1%}    {done/MB:.0f} / {total/MB:.0f} MB')
    for i,name,size,sha in entries:
        path = folder(i)/name
        if path.is_file():
            with path.open('rb') as src:
                transfer(src, None, size, sha, cancel, advance)
            continue
        if not download:
            raise ValueError('Install model first')
        path.parent.mkdir(parents=True,exist_ok=True)
        tmp = path.with_suffix(path.suffix+'.part')
        url = 'https://huggingface.co/{repo}/resolve/{revision}/'.format(**CAT[i])+name
        try:
            with urllib.request.build_opener(SecureRedirect).open(url,timeout=30) as src, tmp.open('xb') as out:
                transfer(src, out, size, sha, cancel, advance)
            check(cancel)
            tmp.rename(path)
        finally:
            tmp.unlink(missing_ok=True)

def free_memory():
    result = subprocess.check_output([r'C:\Windows\System32\nvidia-smi.exe','--query-gpu=memory.free','--format=csv,noheader,nounits'], creationflags=0x08000000,timeout=6)
    return int(result.splitlines()[0])

def load_reference(raw, size):
    from PIL import Image, ImageOps
    if len(raw) > 24*MB:
        raise ValueError('Use a PNG or JPEG under 24 MB')
    with Image.open(io.BytesIO(raw), formats=['JPEG','PNG']) as im:
        if im.width*im.height > 16000000 or getattr(im,'is_animated',False):
            raise ValueError('Use a single image up to 16 megapixels')
        im.verify()
    with Image.open(io.BytesIO(raw), formats=['JPEG','PNG']) as im:
        return ImageOps.fit(ImageOps.exif_transpose(im).convert('RGB'),size)

def render(index, prompt, reference, cancel, status):
    if free_memory() < (5200 if index in MOTION else 4200):
        raise ValueError('Too little free VRAM. Wait for other GPU work to finish.')
    prepare(index,False,cancel,status)
    free = free_memory()
    compact = index in MOTION and free < 6000
    if free < (5200 if index in MOTION else 4200):
        raise ValueError("GPU memory changed. Try again later.")
    status('Loading local components…')
    import torch
    from diffusers import (AutoPipelineForText2Image, AutoPipelineForImage2Image,
        AnimateDiffPipeline, AnimateDiffVideoToVideoPipeline, MotionAdapter, EulerDiscreteScheduler)
    from safetensors.torch import load_file
    if not torch.cuda.is_available():
        raise ValueError('CUDA runtime required')
    # Leave room for the desktop and other GPU clients. Never evict another process.
    available,total=torch.cuda.mem_get_info()
    if isinstance(total,int):
        limit=min(available-1024**3,total*3//4)
        if compact:
            limit=min(limit,3*1024**3)
        if limit<=0:
            raise ValueError("GPU memory pressure")
        torch.cuda.set_per_process_memory_fraction(limit/total)
    options=dict(torch_dtype=torch.float16,variant='fp16',local_files_only=True,use_safetensors=True)
    base=AutoPipelineForText2Image.from_pretrained(str(folder(0 if index in MOTION else index)),**options)
    def step(pipe, i, t, values):
        check(cancel)
        if i % 3 == 0 and torch.cuda.mem_get_info()[0] < 512*1024**2:
            raise ValueError("Paused for GPU memory pressure. Try again later.")
        status(f'Generating · step {i+1}')
        return values
    args=dict(prompt=prompt,callback_on_step_end=step)
    check(cancel)
    if index in MOTION:
        adapter=MotionAdapter().to(dtype=torch.float16)
        adapter.load_state_dict(load_file(str(folder(index)/f'animatediff_lightning_{MOTION[index]}step_diffusers.safetensors')))
        cls=AnimateDiffVideoToVideoPipeline if reference else AnimateDiffPipeline
        pipe=cls(vae=base.vae,text_encoder=base.text_encoder,tokenizer=base.tokenizer,
                  unet=base.unet,motion_adapter=adapter,scheduler=EulerDiscreteScheduler.from_config(
                  base.scheduler.config,timestep_spacing='trailing',beta_schedule='linear'))
        # SD 1.5 needs text guidance to keep short clips close to the prompt.
        args.update(height=256,width=384,num_inference_steps=MOTION[index],guidance_scale=3.)
        if reference:
            args.update(video=[[reference]*8],strength=0.75)
        else:
            args.update(num_frames=8)
    else:
        pipe=AutoPipelineForImage2Image.from_pipe(base) if reference else base
        args.update(num_inference_steps=(2 if reference else 1) if index==2 else 18,
                    guidance_scale=0. if index==2 else 7.)
        if reference:
            args.update(image=reference,strength=0.6)
        else:
            args.update(width=512,height=512)
    if compact:
        status("Low VRAM · streaming video layers from CPU")
        pipe.enable_sequential_cpu_offload()
    else:
        pipe.enable_model_cpu_offload()
    pipe.vae.enable_slicing()
    pipe.vae.enable_tiling()
    try:
        with torch.inference_mode():
            output=pipe(**args)
            check(cancel)
            if index in MOTION:
                frames=output.frames[0]
                import numpy as np
                pixels=np.array([np.asarray(f) for f in frames],dtype=np.float32)/255
                status("Checking all frames locally…")
                # Check every frame, including on low-memory cards. Keep the original
                # checker and preprocessing, and never expose an unchecked frame.
                if len(frames)!=8:
                    raise ValueError("Incomplete video")
                device=torch.device("cuda" if torch.cuda.mem_get_info()[0]>=3072*1024**2 else "cpu")
                base.safety_checker.to(device=device,dtype=torch.float32)
                _,flags=base.run_safety_checker(pixels,device,torch.float32)
                if flags is None or len(flags)!=len(frames) or any(flags):
                    raise ValueError('Clip withheld by safety check')
                return frames
            if any(output.nsfw_content_detected or []):
                raise ValueError('Image withheld by safety check')
            return output.images
    finally:
        pipe.maybe_free_model_hooks()


def send(kind, **values):
    sys.stdout.buffer.write(json.dumps(dict(kind=kind, **values)).encode("ascii")+b"\n")
    sys.stdout.buffer.flush()


def send_media(frames):
    if len(frames) not in (1,8):
        raise ValueError("Unexpected frame count")
    w,h = frames[0].size
    if (w,h) not in ((512,512),(384,256)) or any(f.size!=(w,h) for f in frames):
        raise ValueError("Unexpected preview size")
    output = io.BytesIO()
    if len(frames)==1:
        frames[0].save(output,format="PNG")
    else:
        frames[0].save(output,format="GIF",save_all=True,append_images=frames[1:],duration=125,loop=0)
    blob = output.getvalue()
    send("media", width=w, height=h, frames=len(frames), length=len(blob))
    sys.stdout.buffer.write(blob)
    for frame in frames:
        sys.stdout.buffer.write(frame.convert("RGBA").tobytes())
    sys.stdout.buffer.flush()


def mutex(name):
    api=ctypes.windll.kernel32
    api.CreateMutexW.restype=ctypes.c_void_p
    handle=api.CreateMutexW(None,False,name)
    if not handle or api.GetLastError()==183:
        raise ValueError("Another Studio operation is active. Close it before continuing.")
    return handle


def install_dependencies():
    # No package resolver, builds, custom entry points, or global site packages.
    import zipfile
    from urllib.parse import urlsplit
    target=ROOT/"python"
    if Path(sys.executable).resolve()!= (target/"python.exe").resolve():
        raise ValueError("Use the private interpreter")
    lock=(HERE/"runtime.json").read_bytes()
    packages=json.loads(lock)
    dest=target/"packages"
    dest.mkdir(exist_ok=True)
    part=ROOT/"runtime.whl.part"
    try:
        for number,row in enumerate(packages,1):
            name=row["name"]
            url=row["url"]
            if urlsplit(url).hostname not in ("files.pythonhosted.org","download-r2.pytorch.org") or not url.startswith("https://") or not url.endswith(".whl"):
                raise ValueError("Unsupported runtime source")
            size=row["size"]
            marker=target/("verified-"+row["sha256"])
            if marker.is_file():
                continue
            if shutil.disk_usage(ROOT).free<size+3*1024**3:
                raise ValueError("Need more free disk space")
            send("progress",text=f"Step 2/3 - Package {number}/{len(packages)}: {name}")
            done=0
            def advance(n):
                nonlocal done
                done+=n
                if done//(32*MB)!=(done-n)//(32*MB):
                    send("progress",text=f"{name}   {done/MB:.0f} / {size/MB:.0f} MB")
            with urllib.request.build_opener(SecureRedirect).open(url,timeout=60) as src, part.open("wb") as out:
                transfer(src,out,size,row["sha256"],threading.Event(),advance)
            send("progress",text="Installing "+name)
            with zipfile.ZipFile(part) as wheel:
                for entry in wheel.infolist():
                    if entry.is_dir():
                        continue
                    parts=entry.filename.split("/")
                    if parts[0].endswith(".data") and parts[1] in ("purelib","platlib"):
                        parts=parts[2:]
                    path=dest.joinpath(*parts)
                    if not path.resolve().is_relative_to(dest.resolve()):
                        raise ValueError("Invalid wheel member")
                    path.parent.mkdir(parents=True,exist_ok=True)
                    with wheel.open(entry) as src,path.open("wb") as out:
                        shutil.copyfileobj(src,out,1024*1024)
            marker.touch()
        send("progress",text="Step 3/3 - Checking local media components")
        import importlib
        importlib.invalidate_caches()
        from diffusers import AnimateDiffPipeline, AnimateDiffVideoToVideoPipeline, AutoPipelineForImage2Image
        import PIL, torch, accelerate, safetensors, transformers
        (target/"ready").write_text(hashlib.sha256(lock).hexdigest())
        send("done",text="Media runtime ready")
    finally:
        part.unlink(missing_ok=True)


def worker():
    # Only stdin carries request data. No prompt, paths or pixels on the command line.
    source=sys.stdin.buffer
    msg=json.loads(source.readline(65536))
    op=msg["op"]
    i=msg["index"]
    length=msg["length"]
    if not 0<=i<len(CAT) or not 0<=length<=24*MB:
        raise ValueError("Invalid request")
    raw=source.read(length)
    if len(raw)!=length:
        raise ValueError("Incomplete reference")
    # Rust holds the pipe open. A broken parent releases the CUDA context too.
    def watch():
        if not os.read(sys.stdin.fileno(),1):
            os._exit(1)
    threading.Thread(target=watch,daemon=True).start()
    mutex("Local\\Emancipated.Worker."+hashlib.sha256(str(ROOT).lower().encode()).hexdigest())
    for index,c in enumerate(CAT):
        for name in c["files"]:
            (folder(index)/(name+".part")).unlink(missing_ok=True)
    cancel=threading.Event()
    status=lambda text:send("progress",text=text)
    if op=="dependencies":
        install_dependencies()
    elif op=="inspect":
        try:
            free=free_memory()
        except Exception:
            free=None
        ready=[all((folder(k)/p).is_file() and (folder(k)/p).stat().st_size==n
                   for k,p,n,_ in files(j)) for j in range(len(CAT))]
        send("info",ready=ready,free=free)
    elif op=="install":
        prepare(i,True,cancel,status)
        send("done",text="Installed and verified")
    elif op=="remove":
        for name in CAT[i]["files"]:
            (folder(i)/name).unlink(missing_ok=True)
        send("done",text="Model removed")
    elif op in ("reference","generate"):
        ref=load_reference(raw,(384,256) if i in MOTION else (512,512)) if raw else None
        if op=="reference":
            if ref is None:
                raise ValueError("Select an image")
            send_media([ref])
        else:
            mutex("Local\\Emancipated.Media")
            prompt=msg["prompt"].strip()
            if not prompt or len(prompt)>4000:
                raise ValueError("Enter a prompt up to 4000 characters")
            send_media(render(i,prompt,ref,cancel,status))
    else:
        raise ValueError("Unsupported operation")


if __name__=="__main__":
    try:
        worker()
    except urllib.error.URLError:
        send("error",text="Cannot reach the download host. Check the connection and retry. Verified packages will be reused.")
    except ImportError:
        send("error",text="A media component is missing. Choose Set up runtime to retry.")
    except ValueError as e:
        send("error",text=str(e)[:150] if type(e) is ValueError else "Invalid data")
    except Exception as e:
        send("error",text=type(e).__name__+" · Check format, model files, connection and memory.")

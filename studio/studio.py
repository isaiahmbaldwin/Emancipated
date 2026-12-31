"""One bounded operation per native Studio request over inherited pipes."""
import os, sys, json, hashlib, shutil, threading, io, subprocess, urllib.request
from pathlib import Path
import ctypes

HERE = Path(__file__).resolve().parent
ROOT = Path(os.environ['LOCALAPPDATA']) / 'Emancipated' / 'Media'
CAT = json.loads((HERE / 'weights.json').read_text())
RUNTIME = ROOT / 'env' / 'Scripts' / 'python.exe'
os.environ.update(HF_HUB_OFFLINE='1', TRANSFORMERS_OFFLINE='1', HF_HUB_DISABLE_TELEMETRY='1',
                  HF_HUB_DISABLE_IMPLICIT_TOKEN='1', TOKENIZERS_PARALLELISM='false')
MB = 10**6

MOTION = {1: 4, 3: 2}
# These run in stable-diffusion.cpp instead of PyTorch.
IMAGE, VIDEO = 4, 5
SIZES = {1: (384,256), 3: (384,256), IMAGE: (1024,1024), VIDEO: (832,480)}
FRAMES, FPS = 81, 24
# Model families a file can be imported as: what it runs like, and its picture size.
FAMILIES = {'Z-Image': (IMAGE,(1024,1024)), 'Wan 2.2 TI2V': (VIDEO,(832,480)),
            'SD 1.x': (None,(512,512)), 'SDXL': (None,(1024,1024))}
BUILTIN = len(CAT)
IMPORTS = 'imported'

def kind(index):
    # IMAGE, VIDEO, or None for a complete Stable Diffusion checkpoint and the PyTorch models.
    return FAMILIES[CAT[index]['family']][0] if index >= BUILTIN else index if index in (IMAGE,VIDEO) else None

def dimensions(index):
    return FAMILIES[CAT[index]['family']][1] if index >= BUILTIN else SIZES.get(index,(512,512))

def load_imports():
    # Each imported model is described by a small file beside it.
    del CAT[BUILTIN:]
    for path in sorted((ROOT/IMPORTS).glob('*.json')):
        try:
            row = json.loads(path.read_text(encoding='utf8'))
            like,_ = FAMILIES[row['family']]
            own = {row['file']: [int(row['size']),str(row['sha256']),'',IMPORTS]}
            strict = row['strict'] is not False
        except (ValueError,KeyError,TypeError):
            continue
        # The text encoder, decoder and safety check are shared with the built-in model.
        shared = {n:f for n,f in CAT[like or IMAGE]['files'].items()
                  if len(f)==4 and (like or n.startswith(('safety_checker/','feature_extractor/')))}
        CAT.append(dict(name=Path(row['file']).stem,family=row['family'],strict=strict,imported=True,
            video=like==VIDEO,repo='',revision=IMPORTS,license='Imported · '+row['family'],files={**own,**shared}))

def deps(index):
    return [0, index] if index in MOTION else [index]

def folder(i):
    return ROOT / (CAT[i]['revision'] + ('-2step' if i == 3 else ''))

def files(index):
    # A file is [size, sha256], plus [repo, revision] when another repository holds it.
    for i in deps(index):
        for name, (size, sha, *source) in CAT[i]['files'].items():
            repo, revision = source or (CAT[i]['repo'], CAT[i]['revision'])
            path = (ROOT/revision if source else folder(i))/name
            yield path, f'https://huggingface.co/{repo}/resolve/{revision}/{name}', size, sha

def installed(index):
    return all(p.is_file() and p.stat().st_size==n for p,_,n,_ in files(index))

def remove(index):
    # Keep what another installed model shares, except that the base takes its adapters along.
    keep = {f[0] for j in range(len(CAT)) if j!=index and index not in deps(j) and installed(j) for f in files(j)}
    for name in CAT[index]['files']:
        path = next(f[0] for f in files(index) if f[1].endswith('/'+name))
        if path not in keep:
            path.unlink(missing_ok=True)
    if index >= BUILTIN:
        (ROOT/IMPORTS/(next(iter(CAT[index]['files']))+'.json')).unlink(missing_ok=True)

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
    need = sum(n for p,_,n,_ in entries if not p.exists())
    ROOT.mkdir(parents=True, exist_ok=True)
    if download and shutil.disk_usage(ROOT).free < need + 512*MB:
        raise ValueError('Insufficient disk space')
    done = 0
    def advance(n):
        nonlocal done
        done += n
        status(f'Model files   {done/total:.1%}    {done/MB:.0f} / {total/MB:.0f} MB')
    for path,url,size,sha in entries:
        if path.is_file():
            with path.open('rb') as src:
                transfer(src, None, size, sha, cancel, advance)
            continue
        if not download:
            raise ValueError('Install model first')
        path.parent.mkdir(parents=True,exist_ok=True)
        tmp = path.with_suffix(path.suffix+'.part')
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

def withheld(frames, status, strict=True):
    # The same checker as the older models, on every frame before anything is shown.
    import torch
    from diffusers.pipelines.stable_diffusion.safety_checker import StableDiffusionSafetyChecker
    from transformers import CLIPImageProcessor
    base = folder(0)
    device = 'cuda' if torch.cuda.is_available() and free_memory() >= 2500 else 'cpu'
    checker = StableDiffusionSafetyChecker.from_pretrained(str(base/'safety_checker'),variant='fp16',
        local_files_only=True,use_safetensors=True,torch_dtype=torch.float32).to(device)
    pixels = CLIPImageProcessor.from_pretrained(str(base/'feature_extractor'),local_files_only=True)
    import numpy as np
    with torch.inference_mode():
        for i in range(0,len(frames),9):
            status(f'Checking locally · {i+1} / {len(frames)}')
            batch = frames[i:i+9]
            clip = pixels(batch,return_tensors='pt').pixel_values.to(device)
            _,flags = checker(images=np.zeros((len(batch),1,1,3),dtype=np.float32),clip_input=clip)
            if len(flags)!=len(batch):
                return True
            if not strict and any(flags):
                # Explicit results are allowed, but never together with the concepts the
                # checker marks for special care, which cover minors.
                seen = checker.visual_projection(checker.vision_model(clip)[1])
                near = torch.nn.functional.cosine_similarity(seen[:,None],checker.special_care_embeds[None],dim=-1)
                special = (near > checker.special_care_embeds_weights).any(1).tolist()
                flags = [a and b for a,b in zip(flags,special)]
            if any(flags):
                return True
    return False

LOG = ctypes.CFUNCTYPE(None,ctypes.c_int,ctypes.c_char_p,ctypes.c_void_p)

class Progress(ctypes.Structure):
    _fields_ = [('stage',ctypes.c_char_p),('detail',ctypes.c_char_p),('unit',ctypes.c_char_p),
                ('completed',ctypes.c_int64),('total',ctypes.c_int64),('data',ctypes.c_void_p)]

def compact_render(index, prompt, reference, status):
    # Prompt and pixels stay in this process. The engine reads only the verified weights.
    from PIL import Image
    c = ctypes
    engine = ROOT/'python'/'packages'/'stable-diffusion.cpp'
    paths = [str(f[0]) for f in files(index)]
    like = kind(index)
    if like is None:
        weights = {'model_path':paths[0]}
    else:
        weights = {'diffusion_model_path':paths[0],'llm_path' if like==IMAGE else 't5xxl_path':paths[1],'vae_path':paths[2]}
    os.chdir(engine)  # It finds its GPU backends in the current folder.
    os.add_dll_directory(str(engine))
    lib = c.CDLL(str(engine/'stable-diffusion.dll'))
    def api(name, result, *args):
        f = getattr(lib,name)
        f.restype,f.argtypes = result,args
        return f
    ptr,key = c.c_void_p,c.c_char_p
    error = api('sd_get_last_error',key)
    def ok(code):
        if code:
            raise ValueError('Out of memory. Close other GPU apps and retry.' if code==6 else
                             'Media engine: '+(error() or b'').decode(errors='replace').split(' from ')[0][:110])
    setters = {bool:api('sd_opt_set_bool',c.c_int,ptr,key,c.c_bool),int:api('sd_opt_set_int',c.c_int,ptr,key,c.c_int64),
               float:api('sd_opt_set_float',c.c_int,ptr,key,c.c_double),str:api('sd_opt_set_string',c.c_int,ptr,key,key)}
    def options(kind, values):
        opt = api(f'sd_{kind}_opt_create',ptr)()
        for name,value in values.items():
            ok(setters[type(value)](opt,name.encode(),value.encode() if type(value) is str else value))
        return opt
    log = LOG(lambda *_:None)
    api('sd_set_log_callback',None,ptr,ptr,c.c_bool)(log,None,False)
    # Leave memory for the desktop, as the other models do.
    budget = max(3.,min(free_memory()/1024-1.,6.))
    ctx = ptr()
    ok(api('sd_ctx_create',c.c_int,ptr,ptr)(options('ctx',{**weights,'max_vram':f'{budget:.1f}',
        'params_backend':'cpu','run_once':True,'diffusion_flash_attn':True}),c.byref(ctx)))
    def progress(event, _):
        e = event.contents
        if e.stage==b'sampling':
            status(f'Generating · step {e.completed} / {e.total}')
        elif e.stage:
            status(e.stage.decode(errors='replace').replace('_',' ').capitalize()+'…')
    report = c.CFUNCTYPE(None,c.POINTER(Progress),ptr)(progress)
    ok(api('sd_ctx_set_progress_callback',c.c_int,ptr,ptr,ptr,ptr)(ctx,report,None,None))
    w,h = dimensions(index)
    args = {'prompt':prompt,'width':w,'height':h,'sample.guidance.txt_cfg':1.,'vae_tiling.enabled':True}
    if like!=VIDEO:
        # shortcut: one setting per family, add controls if few-step checkpoints are wanted.
        args.update({'sample.steps':8} if like==IMAGE else {'sample.steps':28,'sample.guidance.txt_cfg':6.,
            'sample.method':'dpm++2m','sample.scheduler':'karras'})
        if reference:
            args['strength'] = .85 if like==IMAGE else .6
    else:
        args.update({'sample.steps':3,'sample.method':'lcm','video_frames':FRAMES,'fps':FPS})
    opt = options('vid_gen' if like==VIDEO else 'img_gen',args)
    if like==VIDEO:
        # The schedule this three-step model was trained on.
        ok(api('sd_opt_set_floats',c.c_int,ptr,key,ptr,c.c_size_t)(opt,b'sample.sigmas',(c.c_float*4)(1,.757,.522,0),4))
    if reference:
        raw = reference.tobytes()
        tensor = api('sd_tensor_create',ptr,c.c_int32,c.c_size_t,ptr,key,c.c_size_t)(1,3,(c.c_int64*3)(3,w,h),raw,len(raw))
        ok(api('sd_opt_set_tensor',c.c_int,ptr,key,ptr)(opt,b'init_image',tensor))
    result = ptr()
    ok(api('sd_generate_video' if like==VIDEO else 'sd_generate_image',c.c_int,ptr,ptr,ptr)(ctx,opt,c.byref(result)))
    count = api('sd_result_get_image_count',c.c_size_t,ptr)(result)
    image,data = api('sd_result_get_image',ptr,ptr,c.c_size_t),api('sd_tensor_data',ptr,ptr)
    bytes_ = api('sd_tensor_byte_size',c.c_size_t,ptr)
    frames = []
    for i in range(count):
        tensor = image(result,i)
        if bytes_(tensor)!=w*h*3:
            raise ValueError('Unexpected preview size')
        frames.append(Image.frombytes('RGB',(w,h),c.string_at(data(tensor),w*h*3)))
    api('sd_result_free',None,ptr)(result)
    api('sd_ctx_free',None,ptr)(ctx)
    return frames

def identify(path):
    # Read by the engine from the file's own header, before anything is copied.
    engine = ROOT/'python'/'packages'/'stable-diffusion.cpp'
    os.chdir(engine)
    os.add_dll_directory(str(engine))
    lib = ctypes.CDLL(str(engine/'stable-diffusion.dll'))
    lib.sd_ctx_opt_create.restype = ctypes.c_void_p
    lib.sd_get_model_version_name.restype = ctypes.c_char_p
    log = LOG(lambda *_:None)  # Kept while the engine can still call it.
    lib.sd_set_log_callback(log,None,ctypes.c_bool(False))
    opt,ctx = ctypes.c_void_p(lib.sd_ctx_opt_create()),ctypes.c_void_p()
    if lib.sd_opt_set_string(opt,b'model_path',str(path).encode()) or lib.sd_ctx_create(opt,ctypes.byref(ctx)):
        return 'Unknown'
    name = (lib.sd_get_model_version_name(ctx) or b'Unknown').decode()
    lib.sd_ctx_free(ctx)
    return name

def import_model(source, strict, cancel, status):
    source = Path(source)
    # Only formats that hold plain weights. Pickled checkpoints can run code.
    if source.suffix.lower() not in ('.gguf','.safetensors') or not source.is_file():
        raise ValueError('Choose a .gguf or .safetensors model file')
    status('Checking the model type…')
    family = identify(source)
    if family not in FAMILIES:
        raise ValueError(f'This type is not supported ({family}). Use Z-Image, Wan 2.2 5B, SDXL or SD 1.5.')
    home = ROOT/IMPORTS
    home.mkdir(parents=True,exist_ok=True)
    target,note = home/source.name,home/(source.name+'.json')
    size = source.stat().st_size
    if target.exists() and not target.samefile(source) and not note.exists():
        target.unlink()  # Left by an import that did not finish.
    if not target.exists():
        try:
            os.link(source,target)  # No second copy on the same drive.
        except OSError:
            if shutil.disk_usage(home).free < size+512*MB:
                raise ValueError('Insufficient disk space')
            status('Copying the model…')
            shutil.copyfile(source,target)
    elif target.stat().st_size != size:
        raise ValueError('Another model has this file name. Rename the file or remove that model.')
    status('Reading the model…')
    with target.open('rb') as f:
        sha = hashlib.file_digest(f,'sha256').hexdigest()
    part = note.with_suffix('.tmp')
    with part.open('w',encoding='utf8') as f:
        json.dump(dict(file=source.name,family=family,size=size,sha256=sha,strict=strict),f)
        f.flush()
        os.fsync(f.fileno())  # A power cut must not leave an empty record.
    part.replace(note)
    load_imports()
    index = next(i for i in range(BUILTIN,len(CAT)) if CAT[i]['name']==source.stem and source.name in CAT[i]['files'])
    prepare(index,True,cancel,status)

def render(index, prompt, reference, cancel, status):
    if free_memory() < (5200 if index in MOTION or kind(index)==VIDEO else 4200):
        raise ValueError('Too little free VRAM. Wait for other GPU work to finish.')
    prepare(index,False,cancel,status)
    if index in (IMAGE,VIDEO) or index >= BUILTIN:
        status('Loading local components…')
        frames = compact_render(index,prompt,reference,status)
        # Anything made from a supplied picture always gets the full check.
        if withheld(frames,status,bool(reference) or CAT[index].get('strict',True)):
            raise ValueError(('Clip' if kind(index)==VIDEO else 'Image')+' withheld by safety check')
        return frames
    free = free_memory()
    compact = index in MOTION and free < 6000
    if free < (5200 if index in MOTION or kind(index)==VIDEO else 4200):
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
    if len(frames) not in (1,8,FRAMES):
        raise ValueError("Unexpected frame count")
    w,h = frames[0].size
    if (w,h) not in ((512,512),*SIZES.values()) or any(f.size!=(w,h) for f in frames):
        raise ValueError("Unexpected preview size")
    output = io.BytesIO()
    if len(frames)==1:
        frames[0].save(output,format="PNG")
    elif len(frames)==FRAMES:
        import av
        with av.open(output,"w",format="mp4") as movie:
            stream = movie.add_stream("libx264",rate=FPS,options={"crf":"18"})
            stream.width,stream.height,stream.pix_fmt = w,h,"yuv420p"
            for frame in frames:
                movie.mux(stream.encode(av.VideoFrame.from_image(frame)))
            movie.mux(stream.encode())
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
            if urlsplit(url).hostname not in ("files.pythonhosted.org","download-r2.pytorch.org","github.com") or not url.startswith("https://") or not url.endswith((".whl",".zip")):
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
                    if url.endswith(".zip"):
                        # The media engine is a plain archive. Only its libraries and licenses are used.
                        if not entry.filename.endswith((".dll",".txt")):
                            continue
                        parts=[name,*parts]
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
        import PIL, av, torch, accelerate, safetensors, transformers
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
    load_imports()
    if not 0<=i<len(CAT) or CAT[i]["name"]!=msg.get("name",CAT[i]["name"]) or not 0<=length<=24*MB:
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
    for index in range(len(CAT)):
        for path,*_ in files(index):
            path.with_suffix(path.suffix+".part").unlink(missing_ok=True)
    cancel=threading.Event()
    status=lambda text:send("progress",text=text)
    if op=="dependencies":
        install_dependencies()
    elif op=="inspect":
        try:
            free=free_memory()
        except Exception:
            free=None
        send("info",ready=[installed(j) for j in range(len(CAT))],free=free,imported=len(CAT)-BUILTIN)
        for c in CAT[BUILTIN:]:
            send("model",**c)
    elif op=="install":
        prepare(i,True,cancel,status)
        send("done",text="Installed and verified")
    elif op=="import":
        import_model(msg["path"],msg["strict"] is not False,cancel,status)
        send("done",text="Model imported")
    elif op=="remove":
        remove(i)
        send("done",text="Model removed")
    elif op in ("reference","generate"):
        ref=load_reference(raw,dimensions(i)) if raw else None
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

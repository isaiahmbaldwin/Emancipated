"""Local media window. Prompt and decoded pixels never enter the installer."""
import os, sys, json, hashlib, shutil, threading, queue, subprocess, urllib.request
from pathlib import Path
import tkinter as tk
from tkinter import filedialog, messagebox, ttk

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

def load_reference(path, size):
    from PIL import Image, ImageOps
    if Path(path).stat().st_size > 24*MB:
        raise ValueError('Use a PNG or JPEG under 24 MB')
    with Image.open(path, formats=['JPEG','PNG']) as im:
        if im.width*im.height > 16000000 or getattr(im,'is_animated',False):
            raise ValueError('Use a single image up to 16 megapixels')
        im.verify()
    with Image.open(path, formats=['JPEG','PNG']) as im:
        return ImageOps.fit(ImageOps.exif_transpose(im).convert('RGB'),size)

def render(index, prompt, reference, cancel, status):
    if free_memory() < (6000 if index in MOTION else 4200):
        raise ValueError('Too little free VRAM. Wait for other GPU work to finish.')
    prepare(index,False,cancel,status)
    status('Loading local components…')
    import torch
    from diffusers import (AutoPipelineForText2Image, AutoPipelineForImage2Image,
        AnimateDiffPipeline, AnimateDiffVideoToVideoPipeline, MotionAdapter, EulerDiscreteScheduler)
    from safetensors.torch import load_file
    if not torch.cuda.is_available():
        raise ValueError('CUDA runtime required')
    options=dict(torch_dtype=torch.float16,variant='fp16',local_files_only=True,use_safetensors=True)
    base=AutoPipelineForText2Image.from_pretrained(str(folder(0 if index in MOTION else index)),**options)
    def step(pipe, i, t, values):
        check(cancel)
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
        args.update(height=256,width=384,num_inference_steps=MOTION[index],guidance_scale=1.)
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
                _,flags=base.run_safety_checker(pixels,torch.device('cpu'),torch.float16)
                if flags is None or any(flags):
                    raise ValueError('Clip withheld by safety check')
                return frames
            if any(output.nsfw_content_detected or []):
                raise ValueError('Image withheld by safety check')
            return output.images
    finally:
        pipe.maybe_free_model_hooks()

class Window:
    def __init__(self,root):
        self.root=root
        # Only weights can have a partial file. Prompts and frames live in RAM.
        for index in range(len(CAT)):
            for name in CAT[index]['files']:
                (folder(index)/(name+'.part')).unlink(missing_ok=True)
        root.title('Emancipated  /  Studio')
        root.configure(bg='#151517')
        root.geometry('840x700')
        self.frames=[]
        self.path=''
        self.busy=False
        self.events=queue.SimpleQueue()
        self.cancel=threading.Event()
        self.private=tk.BooleanVar(value=True)
        self.preview_index=0
        self.status=tk.StringVar()
        self.info=tk.StringVar()
        def row():
            r=tk.Frame(root,bg='#151517')
            r.pack(fill='x',padx=24,pady=5)
            return r
        def button(r,label,action):
            tk.Button(r,text=label,command=action,relief='flat',bg='#2e2d30',fg='white',
                      font=('Segoe UI Semibold',10),padx=12,pady=5).pack(side='left',padx=(0,6))
        top=row()
        tk.Label(top,text='EMANCIPATED  /  STUDIO',bg='#151517',fg='#ff884b',
                 font=('Segoe UI Semibold',16)).pack(side='left')
        tk.Checkbutton(top,text='Incognito',variable=self.private,command=self.toggle,
                       bg='#151517',fg='white',selectcolor='#28282b').pack(side='right')
        r=row()
        self.model=ttk.Combobox(r,state='readonly',width=29,values=['Image · SD 1.5','Video · AnimateDiff Lightning','Image · SD Turbo','Video · Lightning 2-step'])
        self.model.current(0)
        self.model.pack(side='left',padx=(0,10))
        self.model.bind('<<ComboboxSelected>>',self.select)
        button(r,'Install',self.install)
        button(r,'Remove',self.remove)
        button(r,'Files + license',self.details)
        tk.Label(row(),textvariable=self.info,bg='#151517',fg='#cbcbcf',justify='left').pack(anchor='w')
        tk.Label(row(),text='Private previews stay in memory. Save As creates a file. Windows and driver logs are outside Studio.',bg='#151517',fg='#aaaab0').pack(anchor='w')
        self.prompt=tk.Text(row(),height=3,bg='#202023',fg='white',insertbackground='white',font=('Segoe UI',12),wrap='word')
        self.prompt.pack(fill='x')
        r=row()
        button(r,'Reference',self.reference)
        button(r,'Clear',self.clear)
        button(r,'Generate',self.generate)
        button(r,'Cancel',self.cancel.set)
        button(r,'Save as',self.save)
        tk.Label(row(),textvariable=self.status,bg='#151517',fg='#ff9954',wraplength=760).pack(anchor='w')
        self.preview=tk.Label(root,bg='#151517',fg='#aaaab0',text='Local only   /   Nothing saved until you export')
        self.preview.pack(expand=True)
        self.selection=0
        self.apply_privacy()
        self.select()
        self.poll()
        root.protocol('WM_DELETE_WINDOW',self.close)

    def select(self,event=None):
        if self.busy:
            self.model.current(self.selection)
            return
        i=self.selection=self.model.current()
        self.clear()
        size=sum(n for _,_,n,_ in files(i))/1e9
        installed=all((folder(k)/p).is_file() for k,p,*_ in files(i))
        self.info.set(f'{LICENSE[i]}  ·  {size:.2f} GB  ·  '+ ('384×256, 8 frames · 6000 MiB free VRAM' if i in MOTION else '512×512 · 4200 MiB free VRAM')+
                      ('\nInstalled · verified before rendering' if installed else '\nModel download required'))
        try:
            self.status.set(f'{free_memory()} MiB free · '+('Runtime ready' if RUNTIME.exists() else 'Set up the local Python runtime before generating.'))
        except Exception:
            self.status.set('NVIDIA memory check unavailable')

    def details(self):
        w=tk.Toplevel(self.root)
        t=tk.Text(w,wrap='word',width=94,height=29)
        t.pack()
        for i in deps(self.selection):
            t.insert('end',f"{LICENSE[i]}\nhttps://huggingface.co/{CAT[i]['repo']}/tree/{CAT[i]['revision']}\n")
            for p,(n,h) in CAT[i]['files'].items():
                t.insert('end',f'{p}   {n} bytes\nSHA-256 {h}\n')
        t.configure(state='disabled')

    def install(self):
        if self.busy:return
        i=self.selection
        if messagebox.askokcancel('Download model',self.info.get()+'\nReview Files + License first. Download verified files from Hugging Face? No prompts or images are sent.'):
            self.run(lambda status:prepare(i,True,self.cancel,status))

    def remove(self):
        if self.busy:return
        i=self.selection
        if messagebox.askyesno('Remove local weights?',NAMES[i]+(' is also required for video.' if i==0 else '')+' Remove from this device?'):
            for path in CAT[i]['files']:
                (folder(i)/path).unlink(missing_ok=True)
            self.select()

    def reference(self):
        if self.busy:return
        path=filedialog.askopenfilename(filetypes=[('Still image','*.png *.jpg *.jpeg')])
        if path:
            try:
                image=load_reference(path,(384,256) if self.selection in MOTION else (512,512))
                self.frames=[]
                self.path=image
                self.show(image)
                self.status.set('Reference loaded locally. Clear to return to text only.')
            except Exception:
                self.status.set('Could not read image. Check runtime, format and size.')

    def generate(self):
        if self.busy:return
        text=self.prompt.get('1.0','end').strip()
        if not text:return
        i=self.selection
        ref=self.path
        self.run(lambda status:render(i,text,ref,self.cancel,status))

    def run(self,fn):
        self.busy=True
        self.cancel.clear()
        self.status.set('Starting…')
        def work():
            try:
                result=fn(lambda s:self.events.put(('progress',s)))
                check(self.cancel)
                self.events.put(('done',result))
            except ImportError:
                self.events.put(('error','Missing runtime. Follow the Studio setup instructions.'))
            except (ValueError,InterruptedError) as e:
                self.events.put(('error',str(e)[:140]))
            except Exception as e:
                self.events.put(('error',type(e).__name__+' · Check runtime, model files and available memory.'))
        threading.Thread(target=work,daemon=True).start()

    def poll(self):
        while not self.events.empty():
            key,data=self.events.get()
            if key!='progress':
                self.busy=False
            if key=='done':
                if data:
                    self.frames=data
                    self.play(data,0)
                    self.status.set('Ready · Save As to export')
                else:
                    self.select()
            else:self.status.set(data)
        self.root.after(100,self.poll)

    def show(self,image):
        from PIL import ImageTk
        image=image.copy()
        image.thumbnail((512,320))
        self.photo=ImageTk.PhotoImage(image)
        self.preview.configure(image=self.photo,text='')

    def play(self,frames,n):
        if frames is not self.frames:return
        self.show(frames[n])
        if len(frames)>1:self.root.after(125,self.play,frames,(n+1)%len(frames))

    def save(self):
        if not self.frames or self.busy:return
        video=len(self.frames)>1
        ext='.gif' if video else '.png'
        path=filedialog.asksaveasfilename(defaultextension=ext,filetypes=[('Animation' if video else 'Image','*'+ext)])
        if path:
            if video:self.frames[0].save(path,format='GIF',save_all=True,append_images=self.frames[1:],duration=125,loop=0)
            else:self.frames[0].save(path,format='PNG')

    def apply_privacy(self):
        import ctypes
        self.root.update_idletasks()
        hwnd=int(self.root.frame(),16)
        ctypes.windll.user32.SetWindowDisplayAffinity(ctypes.c_void_p(hwnd),17 if self.private.get() else 0)
        self.root.title('Emancipated  /  Studio' + ('  /  Incognito' if self.private.get() else ''))

    def toggle(self):
        if self.busy:self.private.set(not self.private.get())
        else:
            self.clear()
            self.apply_privacy()

    def clear(self):
        if self.busy:return
        self.prompt.delete('1.0','end')
        self.frames=[]
        self.path=''
        self.photo=None
        self.preview.configure(image='',text='Local only   /   Nothing saved until you export')
        self.status.set('')

    def close(self):
        self.cancel.set()
        self.root.destroy()

if __name__=='__main__':
    import ctypes
    ctypes.windll.kernel32.CreateMutexW.restype=ctypes.c_void_p
    lock=ctypes.windll.kernel32.CreateMutexW(None,False,"Local\\Emancipated.Media")
    if not lock or ctypes.windll.kernel32.GetLastError()==183:sys.exit(1)
    window=tk.Tk()
    app=Window(window)
    if '--check' in sys.argv:
        app.prompt.insert("1.0","synthetic")
        app.frames=["sample"]
        app.private.set(False)
        app.toggle()
        assert not app.frames and not app.prompt.get('1.0','end').strip()
        app.model.current(1)
        app.select()
        assert "384" in app.info.get()
        app.private.set(True)
        app.path=object()
        app.toggle()
        assert not app.path and not app.frames
        app.model.current(3)
        app.select()
        assert "384" in app.info.get()
        window.after(250,app.close)
    window.mainloop()

"""Build a separate Chat + Studio crate from an allowlist. Run from the repo root."""
from pathlib import Path as P
import json, shutil, re
out=P('target/chat-studio')
out.mkdir(parents=True,exist_ok=True)
def read(p):
    return P(p).read_text(encoding="utf-8")
def put(name,data):
    path=out/name
    path.parent.mkdir(exist_ok=True,parents=True)
    if not path.exists() or read(path)!=data:
        path.write_text(data,encoding='utf-8',newline='\n')
def cut(s,start,end):
    a=s.index(start)
    return s[a:s.index(end,a)]
for path in ['style-kit/index.html','style-kit/tokens.json','style-kit/tokens.css','src/mark.rs','src/style.rs','LICENSE','studio/studio.py','studio/weights.json','studio/runtime.json','studio/prepare-runtime.ps1']:
    t=read(path)
    if path.startswith("studio/"):
        t=t.replace("'Emancipated' / 'Media'", "'Emancipated Chat' / 'Media'").replace(r"Emancipated\Media",r"Emancipated Chat\Media")
    put(path,t)
for d in ['fonts','native/include']:
    shutil.copytree(d,out/d,dirs_exist_ok=True)
for f in ['bridge.cpp','voice.cpp']:
    shutil.copyfile('native/'+f,out/'native'/f)
build=read('build.rs')
put('build.rs','\n'.join(l for l in build.splitlines() if 'desktop.cpp' not in l and 'window_reader.cpp' not in l))
meta=read('Cargo.toml')
meta=meta[:meta.index('[lib]')]+meta[meta.index('[dependencies]'):]
put("Cargo.toml",meta.replace('name = "emancipated"','name = "emancipated-chat"').replace('version = "1.2.0"','version = "1.2.0-rc.1"'))
put("Cargo.lock",read("Cargo.lock").replace('name = "emancipated"\nversion = "1.2.0"', 'name = "emancipated-chat"\nversion = "1.2.0-rc.1"'))
ui=read("src/main.rs")
put("src/widgets.rs",cut(ui,'fn ink_text(', 'fn folder(')+cut(ui,'fn app_icon()', 'fn main()'))
put("src/bird.rs",read("src/bird.rs").split('pub fn icon()')[0])
put("src/studio.rs",read("src/studio.rs").split('#[cfg(test)]')[0].replace(r'Emancipated\Media',r'Emancipated Chat\Media'))
v=read('src/vault.rs')
put('src/storage.rs',cut(v,'use std::{','#[derive(Default')+cut(v,'fn protect(', 'impl Vault {').replace('fn protect(', 'pub fn protect('))
v=read('src/voice.rs')
put("src/voice.rs",v.split('#[cfg(test)]\nmod tests')[0].split('/// The next part of a streaming')[0]+'\n'+v[v.index('pub fn ambient('):])
e=read("src/engine.rs")
# Only native inference, sampling and prompt formatting. No worker, jobs or tool protocol.
engine=e[:e.index('use crate::about')]+'''
use crate::catalog::Template;
const WINDOW: usize = 8192;
pub enum Event {Text(String), Status(String), End{speed:f32,limited:bool,trimmed:bool}}
'''+cut(e,'#[derive(Clone, Copy, PartialEq)]\npub enum Role','impl From<Model>').replace('    Tool,\n','')+cut(e,'pub fn restrict_dlls','pub fn worker(')+cut(e,'fn shared(', 'fn tidy_title(')+cut(e,'pub struct Engine {','    /// One quick Freebird')+cut(e,'    pub fn generate(', 'fn chat_system(')+cut(e,'pub fn cap(', 'fn shrink(')+'''
fn shrink(msgs:&mut Vec<Msg>)->bool {
    if msgs.len()<3 { return false; }
    msgs.drain(..2);true
}
'''+cut(e,'fn prompt(', '#[cfg(test)]')
engine=engine.replace('        agent: bool,\n','')
engine=engine.replace(cut(engine,'            // Anything after a tool call','        }\n        if visible'),'')
engine=engine.replace(cut(engine,'            // A page or file','        }\n    }\n    if phi'),'')
put("src/engine.rs",engine)
c=read("src/catalog.rs")
catalog=c[:c.index('#[derive(Clone, Copy)]\npub struct Model')]+cut(c,'pub const SPEECH_FILE','const SPEECH:')+cut(c,'const SPEECH_BYTES','const VOICES:')+cut(c,'fn install(', '#[cfg(test)]')
catalog=catalog.replace(cut(catalog,'        match source {','            Source::Registry(url) | Source::Url(url) => {')+'            Source::Registry(url) | Source::Url(url) => {','        { let url=source;').replace('    source: Source,','    source: String,').replace('            }\n        }\n','        }\n',1)
assets=json.loads(read("assets.json"))
catalog+='''
pub const NAMES:[&str;3]=["SmolLM2 1.7B","Qwen3 4B","Whisper Base English"];
pub const FILES:[&str;3]=["smollm2-1.7b.gguf","qwen3-4b.gguf",SPEECH_FILE];
pub const BYTES:[u64;3]=[1820414656,2497280480,SPEECH_BYTES];
pub fn ready(root:&Path,id:usize)->bool {
    root.join("models").join(FILES[id]).metadata().is_ok_and(|f|f.is_file()&&f.len()==BYTES[id])
}
pub fn download(root:&Path,id:usize,done:&AtomicU64)->io::Result<()> {
    let digest=[SMOL,QWEN,SPEECH_DIGEST][id];
    let url=if id==2{SPEECH_URL.into()}else{
        let family=["smollm2","qwen3"][id];
        format!("https://registry.ollama.ai/v2/library/{family}/blobs/sha256:{digest}")
    };
    let folder=root.join("models");
    fs::create_dir_all(&folder)?;
    install(&folder,FILES[id],BYTES[id],Some(digest.into()),url,done)
}
'''.replace("SMOL",json.dumps(assets['models/smollm2-1.7b.gguf'])).replace("QWEN",json.dumps(assets['models/qwen3-4b.gguf']))
put("src/catalog.rs",catalog)
put("src/main.rs",read("bounded/main.rs"))
for path in (out/'src').glob("*.rs"):
    for token in ['agent::','desktop::','cloud::','mcp::','tool_call','app_proposal(', 'freebird::','ExecutionPolicy','window_reader','abliterated']:
        if token in read(path):
            raise ValueError(f"{path} contains {token}")

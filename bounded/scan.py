"""Check the installer and each payload item for private paths and forbidden executables."""
from pathlib import Path
import hashlib, re, sys
pkg=Path(sys.argv[1])
setup=next(pkg.glob('*-Setup.exe'))
root=pkg/'payload'
manifest={n.replace('\\','/'):sha for sha,n in (row.split('  ',1) for row in (pkg/'manifest.sha256').read_text().splitlines())}
items={p.relative_to(root).as_posix():p for p in root.rglob('*') if p.is_file()}
assert set(items)==set(manifest)
assert {p for p in items if p.lower().endswith('.exe')}=={'Emancipated-Chat.exe','runtime/whisper/whisper-cli.exe'}
assert {p for p in items if p.lower().endswith(('.py','.bat','.cmd','.ps1','.vbs','.js'))}=={'studio/studio.py','studio/prepare-runtime.ps1'}
banned=rb'(?i)(?:[a-z]:[\\/]users[\\/]|coding projects[\\/]|emancipated-cli|mcp-catalog|claude\.exe|codex\.exe|abliterated|[.]mcp[.]json|[.]vault\x00|github_pat_[a-z0-9_]{20}|gh[pousr]_[a-z0-9_]{30}|sk-[a-z0-9_-]{25}|-----BEGIN (?:RSA |OPENSSH )?PRIVATE KEY-----)'
for name,path in [*items.items(),('Setup',setup)]:
    data=path.read_bytes()
    if name in manifest:
        assert hashlib.sha256(data).hexdigest().upper()==manifest[name]
    # Keep separate UTF-16 strings separate (e.g. Windows locale names).
    if re.search(banned,data) or any(re.search(banned,x[::2]) for x in re.findall(rb'(?:[ -~]\x00){7,}',data)):
        raise ValueError(f'Inspect path, credential or capability marker in {name}')
    if name=='Emancipated-Chat.exe' and any(x in data for x in (b'<tool_call>',b'agent::run',b'mcp::',b'GetWindowTextW: capture')):
        raise ValueError('Unexpected action marker')
print('Payload hashes and path checks passed for',len(items),'files')
print(setup.name,setup.stat().st_size,hashlib.sha256(setup.read_bytes()).hexdigest())

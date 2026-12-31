# Emancipated Chat + Studio 1.2.0-rc.1

Local Windows x64 candidate for one standard user. The installer copies a fixed, app-local CPU runtime, creates a Start shortcut and leaves existing Emancipated profiles and models untouched. Open **Emancipated Chat + Studio**. Rust, Python, administrator rights and accounts are unnecessary for chat. The program requires a compatible Windows OpenGL driver.

Choose **Settings** to download SmolLM2 1.7B or Qwen3 4B plus optional Whisper Base English. The app verifies each download against its pinned digest. Weight downloads use the fixed Ollama registry and Hugging Face sources. Review [SmolLM2](https://huggingface.co/HuggingFaceTB/SmolLM2-1.7B-Instruct), [Qwen3](https://huggingface.co/Qwen/Qwen3-4B) and [Whisper](https://github.com/openai/whisper) terms before use.

Freebird is a local conversational page. Use Start microphone for a session, or explicitly enable listening on entry under Settings. Nearby voices can submit questions. Whisper transcribes on the PC. Mute ends capture, Escape cancels and stops listening. Closing Freebird clears its temporary conversation. Chat history and explicitly saved notes use Windows user-bound encryption. Incognito keeps its transcript in memory, skips saved notes and clears on leaving. Exports, clipboard contents, OS logs and driver caches are outside this guarantee.

Studio uses the in-app media page. Its separate private runtime and weights require confirmation, disk space, compatible NVIDIA hardware and Internet access during provisioning. Review source, size and license before installing. No weights, private configuration, hosted providers, agents, desktop automation, shell tools, plugins, or MCP endpoints ship in this edition. It uses a different profile from the full app. To remove it after closing, remove the Chat + Studio shortcut and the version under %LOCALAPPDATA%\Programs\Emancipated Chat. Preserve %LOCALAPPDATA%\Emancipated Chat for saved data.

## Developer build

On a licensed VS 2022 build host with checked out headers and cached dependencies, run from the repository root in PowerShell 7. The assembler generates an isolated crate with a separate allowlist and lockfile. Supply the previously verified llama.cpp and Whisper runtime tree. Use a fresh package destination.

```powershell
$env:CARGO_ENCODED_RUSTFLAGS="--remap-path-prefix=$env:USERPROFILE=/builder"+[char]31+"--remap-path-prefix=$((Get-Location).Path)=/src"
python -X utf8 bounded/assemble.py
cargo test --manifest-path target/chat-studio/Cargo.toml --target-dir target/isolated --locked --offline --release -j1
cargo build --manifest-path target/chat-studio/Cargo.toml --target-dir target/isolated --locked --offline --release -j1
./bounded/package.ps1 -Runtime ./runtime
```

Release requires independent Windows clean-machine testing, final dependency and redistribution review, artifact inspection and a release workflow specific to this target. The full application release workflow builds a different package.

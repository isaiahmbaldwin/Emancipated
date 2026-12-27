# Emancipated

A Windows desktop chat app written in Rust with egui and a small native bridge to llama.cpp. Inference runs in the app process. No accounts, API keys, Ollama service, browser, cloud fallback or network listener are required. Freedom mode can optionally use a Claude or ChatGPT plan you already have.

## Use

Open **Emancipated** from Start. **Help** at the bottom of the sidebar explains every feature inside the app. Choose a model in the top left, enter a prompt, and press Enter. Shift+Enter adds a line, Esc stops generation, and Ctrl+N starts a fresh chat in the current mode. Retry replaces the last answer using the current model and effort. Select a chat in the sidebar to resume, rename or delete it. Search covers titles, questions and replies.

| Local model | Approximate file size | Quick | Balanced | Deep |
| --- | ---: | --- | --- | --- |
| Qwen3 8B (default) | 5.23 GB | Direct answer | 384 thinking tokens | 1,536 thinking tokens |
| Qwen3 4B Thinking 2507 | 2.50 GB | 128 thinking tokens | 512 thinking tokens | 1,536 thinking tokens |
| Microsoft Phi-4 Mini Instruct | 2.49 GB | Concise | Explanatory | Detailed |
| Qwen2.5-Coder 7B Instruct | 4.68 GB | Concise | Explanatory | Detailed |
| SmolLM2 1.7B Instruct | 1.82 GB | Concise | Explanatory | Detailed |
| Qwen3 8B Uncensored | 5.03 GB | Direct answer | 384 thinking tokens | 1,536 thinking tokens |
| Qwen2.5-Coder 7B Uncensored | 4.68 GB | Concise | Explanatory | Detailed |
| Foundation-Sec 8B Uncensored | 4.92 GB | 128 thinking tokens | 512 thinking tokens | 1,536 thinking tokens |

The effort slider also sets answer limits of 1,024, 2,048 or 3,072 tokens. These are upper bounds. More effort may improve complex answers but does not guarantee accuracy. Phi, Qwen2.5 and SmolLM2 use instructions and answer limits. The Qwen3 and Foundation-Sec reasoning budgets are enforced by closing the thinking section when it reaches the cap. Reasoning text is not part of saved chat history. The displayed rate counts generated tokens, including thinking, after prompt evaluation.

Only one model is loaded at a time. It stays warm for three minutes after a request. The engine tries CUDA, partial offload and then CPU. Context is 8,192 tokens shared between instructions, memory, recent turns and the new response. Up to 24 turns are included. The app marks replies when older turns were omitted. Switching models within a chat includes recent conversation text.

## Agent mode

Each chat has a **Chat / Agent** switch under the message box. Chat mode is text only. In Agent mode the model can use tools on this PC: `run` (a Windows command), `read`, `write`, `list`, `cd`, `search` and `web`. Every step appears in the conversation with its result. The mode and working folder are saved with the chat. It starts in your home folder. Ask the agent to change folders if you want another one.

By default the agent asks before each command, file write, web search and page fetch, and before opening network (`\\server`) paths. The card shows the full command or file content. Choose **Approve**, **Deny** or **Always this session**, which lasts until you switch chats or close the app. **Settings** has an **Autonomous** option that never asks. A local model can delete or overwrite files by mistake, and a page it reads could mislead it, so keep confirmation on for anything you cannot undo.

`search` sends the query to DuckDuckGo's instant-answer API and, if that has nothing, to Wikipedia. `web` fetches an HTTPS page and keeps its text. Inference stays on this PC. Commands the agent runs can also go online by themselves. One request can take up to 16 steps, and older tool output is dropped to fit the 8,192-token context.

## Freedom mode

**Freedom** in the sidebar, or **Ctrl + Shift + Space** while the app is running, turns the window into a small bar above your other apps. Type or say a task and it works in your real apps: it looks at the screen, uses the mouse and keyboard, opens apps and sites, reads and writes files, runs commands, and can point at things to teach you. Actions start as soon as the model has written each one. You can add instructions while it works.

| What runs it | Sees | Where data goes |
| --- | --- | --- |
| Claude Haiku, Sonnet or Opus | A picture after each step | Anthropic, through your own Claude Code sign-in |
| GPT-6.1 Terra or GPT-6.3 Astra | A picture after each step | OpenAI, through your own ChatGPT app sign-in |
| Any installed local model | The names of the controls in the active window | Nowhere |

The cloud choices start the official Claude Code or Codex program already installed on this PC and use its sign-in, so usage counts toward your plan's limits. Emancipated never reads those credentials. This is meant for your own use on your own plan. Local 8B models manage short tasks such as opening an app or pressing a few buttons, and often fail longer ones.

- **Approval** is needed before commands, file writes, web tools, sending, buying, deleting, installing, or closing a window you did not ask to close. Button names and the model's own judgment decide what counts, so a risky click can be missed. **Autonomous** in Settings removes every question.
- **You come first.** Moving the mouse or typing pauses it. Esc twice within a second, STOP, or saying "stop" ends the task. Input hooks run only during a task and note the time of your input and the Esc key, never what you type.
- The conversation is kept in memory only and is gone when you leave. Freedom is off in Incognito.
- It cannot control programs running as administrator or the Windows permission screen, and it sees a picture per step, not live video.

## Use it from other AI tools

`emancipated-cli.exe mcp` is an [MCP](https://modelcontextprotocol.io) server on standard input and output, with no network port. **Settings** has buttons that add it to Claude Code and ChatGPT, or copy the setup for another tool. It offers `models`, `ask` (a local model), `screen`, `act` (mouse, keyboard, files, commands) and `freedom` (a whole task). Risky actions show a Windows Yes or No question unless you add `--auto`. A connected tool can see your screen, so add only tools you trust. The model is unloaded after three idle minutes. It loads separately from the app's own, so use one at a time on an 8 GB card.

## Calls

**Call** under the message box starts a phone-style conversation with any model. A dot fills the page and moves with whoever is talking. Replies are short and conversational, and start playing as soon as the first sentence is ready. Hanging up leaves the whole call in the chat.

- **Hands-free** keeps the microphone open during the call. Pause for about 0.6 seconds and it answers. Talk over it, click the dot or press Esc to interrupt.
- **Push to talk** records only while you hold F2 or the button.
- Ten natural voices, American and British, are in **Settings** and on the call screen. Choosing one plays a sample.

The first call downloads [Whisper base.en](https://huggingface.co/ggerganov/whisper.cpp) (148 MB) and [Kokoro 82M](https://huggingface.co/hexgrad/Kokoro-82M) (350 MB), both pinned by size and SHA-256. After that, calls work offline. Both run on the CPU, so they take no graphics memory from the chat model. Audio stays in memory and is never written to disk. There is no echo cancellation: the app learns how loudly the microphone hears its own voice and listens for something louder, so interrupting is most reliable with headphones. Calls use Quick effort. Agent approvals always need a click.

## Uncensored models

The three Uncensored models are community abliterated builds published by huihui_ai. Their weights were edited to suppress refusals, for security research on systems you own or are authorized to test. The app adds no content filter to any model. Abliteration greatly reduces refusals but does not guarantee none, and it can lower accuracy. These builds have no safety tuning to fall back on, so check their output before running it.

## Model manager

Open **Models** in the sidebar or click the current model above the chat. Eight models are included in the installation. Two more, Qwen2.5 1.5B and Qwen2.5 7B, can be installed separately. The catalog uses fixed releases and prompt formats. It does not support arbitrary GGUFs or custom URLs.

1. Choose **Install +** on an available model in a regular session.
2. Choose **Local file** to select the matching GGUF on disk, or **Download** to request that release from the Ollama registry. The download uses Windows curl over HTTPS and shares your IP address and the requested file identifier with the registry and its distribution hosts. Chat content is never supplied to curl.
3. Leave the app open until the size and SHA-256 checks finish. Choose **Select** to use the model. Insufficient disk space, a different quantization or a corrupted file will prevent installation.

Installed models work without internet access. Incognito only shows installed choices. Normal and incognito sessions use the same model weights and separate message histories. The light and dark palettes, Archivo display text, Inter body text and Cascadia Mono controls follow Passivity’s Ask AI page.

## Command-line agent

The build also produces `emancipated-cli.exe` next to the app in `%LOCALAPPDATA%\Programs\Emancipated`. It is a local agent, in the spirit of Claude Code, that runs the same bundled models in-process and can operate this PC. Run it from a terminal in the folder you want to work in:

```powershell
& "$env:LOCALAPPDATA\Programs\Emancipated\emancipated-cli.exe"
```

It loads an installed uncensored model by default (Qwen3 8B Uncensored, then the uncensored coder, then Foundation-Sec), or pass `--model <name>`. Tools available to the model: `run` (Windows shell command, in the current working directory), `read`, `write`, `list` (files), `cd` (change the working directory), `search` (DuckDuckGo's instant-answer API, then Wikipedia) and `web` (fetch a URL over HTTPS). It shares its tools and approval rules with Agent mode in the app. `search` and `web` are the built-in internet access. Commands started with `run` can reach the network too. The model calls one tool at a time, reads the result, and keeps going until the task is done. Relative file paths resolve against the working directory, which starts at the folder you launch it in.

By default the agent asks before each command, file write, search or web fetch: answer `y`, `n`, or `a` (always, for this session). Start it with `--yolo` to run every tool without asking, or toggle in-session with `/auto on` and `/auto off`. Other commands: `/model <name>`, `/models`, `/reset`, `/exit`. A one-shot run is `--prompt "…"`.

The models are abliterated and the CLI adds no content filter, so it will attempt whatever you ask. In auto mode a small local model can run destructive commands (deletes, overwrites, bad `git reset`) with no confirmation, and it answers from a quantized 8B model that is often wrong — use it on code and machines you own, keep confirm mode on for anything you cannot undo, and review what it does. Context is 8,192 tokens; older turns in a session are dropped to fit.

## Privacy and limits

- Normal chats, titles, preferences and optional memory are serialized locally. [Windows DPAPI](https://learn.microsoft.com/en-us/windows/win32/api/dpapi/nf-dpapi-cryptprotectdata) protects the library for the current Windows account. Files live under `%LOCALAPPDATA%\Emancipated`. The temporary file is encrypted before it is written. The app saves on submission and completion. Unexpected termination during streaming may lose a partial answer.
- **Memory** is a user-edited note, up to 1,200 characters. It accompanies every regular request. Clearing it does not remove earlier chats. The app never automatically extracts memories.
- **Incognito** uses a separate in-memory conversation and ignores saved notes and chats. Copy and Cut are disabled in this mode. Starting a new chat, exiting the mode or closing the app discards that session. The app requests [Windows capture exclusion](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-setwindowdisplayaffinity) in this mode. There is no guarantee against other screen capture tools, page files, crash dumps, keyloggers, administrators or software running as you. Agent actions in incognito are not logged by the app, but the files they write, the commands they run and the sites they contact are outside its control. A second instance or an unreadable vault causes a temporary-only session.
- The interface renders text without fetching remote content. There is no telemetry or automatic updates, and no online inference unless you choose Claude or ChatGPT in Freedom mode, which then receives your screen and requests. Model output is acted on only in Agent and Freedom modes. Normal-mode clipboard copies can be retained or synced by Windows. Review Windows settings and backup policies as appropriate. File deletion is not secure erasure.
- Model files, executable dependencies, build outputs and local data are excluded from Git. The setup scripts contact public distribution services for downloads. No chat data is needed for setup. Treat the install folder and source of native libraries and weights as trusted. Do not replace them with unverified files.

## Build and install

Use Windows x64, a recent Rust stable MSVC toolchain, Visual Studio C++ Build Tools with the Windows SDK, PowerShell 7 and curl.exe. For GPU acceleration use a CUDA 13.5 compatible NVIDIA driver. Allow roughly 37 GB of free space plus build caches, more when hard links are unavailable. Tested on an RTX 3070 Ti with 8 GB VRAM.

From the repository directory in PowerShell run

```powershell
.\install.ps1
```

The script runs [prepare.ps1](prepare.ps1), checks pinned SHA-256 values in [assets.json](assets.json), builds the locked release, installs under `%LOCALAPPDATA%\Programs\Emancipated` and adds Start menu and desktop shortcuts. It uses matching cached Ollama files when available and otherwise downloads fixed blobs from the Ollama registry. Installed weights use hard links to the prepared models where supported. Removing the source checkout leaves the installed files usable. Editing a hard-linked file in place affects both locations.

For development or offline rebuilding after preparation and Cargo dependency caching

```powershell
cargo run --release --locked --offline
cargo test --release --locked --offline
cargo clippy --release --locked --offline --all-targets -- -D warnings
cargo test --release --locked --offline smoke -- --ignored --nocapture
.\install.ps1 -Prepared
```

The smoke test loads the eight bundled models and requires CUDA. The separate ignored download_and_verify test fetches a temporary 0.99 GB file and removes it after verification. Close the installed app before reinstalling. If the original release is still running, the installer updates shortcuts to the versioned executable while leaving the existing session intact. To uninstall, close the app and remove the install folder and its shortcuts. The separate local data folder contains your history. Preserve it if you want to keep the chats.

### Taskbar icon

The executable carries the orange tile at 16 to 256 pixels. If the taskbar still shows an older icon, unpin Emancipated, start it from the Start menu and pin it again. If that is not enough, Windows is showing a cached icon. Rebuild the cache with these commands, which close and reopen the taskbar and File Explorer windows:

```powershell
Stop-Process -Name explorer -Force
Remove-Item "$env:LOCALAPPDATA\Microsoft\Windows\Explorer\iconcache*" -Force
if (!(Get-Process explorer -ErrorAction SilentlyContinue)) { Start-Process explorer }
```

## Style kit

Open [style-kit/index.html](style-kit/index.html) in a browser for the app's colors, type, spacing, components and icon recipe. [tokens.css](style-kit/tokens.css) and [tokens.json](style-kit/tokens.json) hold the same values for reuse. A test keeps the colors equal to the app's.

## Upstream components

[llama.cpp b13735](https://github.com/ggml-org/llama.cpp/releases/tag/b13735) supplies the matching headers and runtime. [whisper.cpp b5907](https://github.com/ggml-org/whisper.cpp/releases/tag/b5907) supplies speech recognition in `runtime/whisper`. [sherpa-onnx v2.0.4](https://github.com/k2-fsa/sherpa-onnx/releases/tag/v2.0.4) with ONNX Runtime runs the Kokoro voices from `runtime/voice`. Models are standard quantized releases of [Qwen3 8B](https://huggingface.co/Qwen/Qwen3-8B), [Qwen3 4B Thinking](https://huggingface.co/Qwen/Qwen3-4B-Thinking-2507), [Phi-4 Mini Instruct](https://huggingface.co/microsoft/Phi-4-mini-instruct), [Qwen2.5-Coder 7B Instruct](https://huggingface.co/Qwen/Qwen2.5-Coder-7B-Instruct) and [SmolLM2 1.7B Instruct](https://huggingface.co/HuggingFaceTB/SmolLM2-1.7B-Instruct). The uncensored builds are [qwen3-abliterated](https://ollama.com/huihui_ai/qwen3-abliterated), [qwen2.5-coder-abliterate](https://ollama.com/huihui_ai/qwen2.5-coder-abliterate) and [foundation-sec-abliterated](https://ollama.com/huihui_ai/foundation-sec-abliterated), the last based on [Foundation-Sec-8B](https://huggingface.co/fdtn-ai/Foundation-Sec-8B). Upstream licenses are installed alongside the models. The registry lists the same Apache 2.0 text for all three uncensored builds as for Qwen.

[Archivo](fonts/archivo-OFL.txt) and [Inter](fonts/inter-OFL.txt) are embedded under the SIL Open Font License. Their static weights were instantiated from the variable files used by Passivity. Cascadia Mono is read from the local Windows font directory when available.

<div align="center">

# Emancipated

**Private AI for Windows, running on your own PC.**

Chat, make images and video, talk on a call, and let Freebird help you in any app.<br>
Local models run on your computer. No account, no telemetry.

[**Download for Windows 11**](https://github.com/isaiahmbaldwin/Emancipated/releases/latest) · [Install guide](#install) · [How it works](#use) · [Privacy](#privacy-and-limits)

<img src="docs/pictures/home.webp" width="880" alt="The Emancipated home screen in dark mode, with a message box, a model menu and past chats in the sidebar">

</div>

## What it does

| Part | What you get |
| --- | --- |
| **Chat** | Local models for writing, reasoning and code. Or connect the Claude or ChatGPT plan you already have. |
| **Studio** | Images and short videos from a description or a reference image. Import your own models. |
| **Freebird** | A small bar that looks at your screen, shows you what to click, and does tasks in your real apps. |
| **Agent mode** | Works with files, commands and the web. Asks before each action unless you change that. |
| **Calls** | Talk out loud with any model and interrupt it whenever you like. |
| **Projects and memory** | Chats that share context, with facts you can review or turn off. |

### Chat

<img src="docs/pictures/chat.webp" width="880" alt="A chat with Qwen3 8B planning three days in Lisbon">

Pick a model, set how much effort it puts in, and ask. Search past chats, group them into projects, or open Incognito to keep nothing.

### Studio

<img src="docs/pictures/studio.webp" width="880" alt="Studio showing a generated photo of a lighthouse at golden hour, with the prompt above it">

<table>
<tr>
<td width="37%"><img src="docs/pictures/lighthouse.webp" alt="Generated picture of a white lighthouse on a rocky coast"></td>
<td width="63%"><img src="docs/pictures/clip.webp" alt="Generated video of a golden retriever puppy running along a beach"></td>
</tr>
<tr>
<td>Z-Image Turbo, 1024 × 1024, about 50 seconds</td>
<td>FastWan 2.2, 832 × 480, 3 seconds long, about 70 seconds</td>
</tr>
</table>

Both were made in Studio on an RTX 3070 Ti with 8 GB. **Import model** adds a Z-Image, Wan 2.2 5B, SDXL or SD 1.5 file of your own.

<img src="docs/pictures/import.webp" width="880" alt="Studio asking to confirm the import of a model file, with an option to withhold explicit results">

### Freebird

<img src="docs/pictures/freebird.webp" width="880" alt="Freebird pointing an arrow at the Crop button of a photo app, with a short instruction card and its floating bar">

Press **Alt+B** and say or type what you want. Freebird draws arrows, circles and notes on the screen, or does the task for you. Press Esc or **Stop** to end it at any time.

### Agent mode

<img src="docs/pictures/agent.webp" width="880" alt="Agent mode listing photos, running a command and writing a summary file, with each step shown">

Every command, file and result appears in the conversation.

<details>
<summary><b>More screens</b>: video, model menu and light mode</summary>
<br>

<img src="docs/pictures/video.webp" width="880" alt="Studio in video mode with a generated clip of a puppy on a beach">
<img src="docs/pictures/models.webp" width="880" alt="The model menu with cloud plans and local models">
<img src="docs/pictures/light.webp" width="880" alt="A coding chat in light mode">

</details>

<sub>These pictures show the real interface filled with made-up chats. The Freebird scene is a simulation in an invented photo app. The lighthouse and the puppy are real Studio results. [How they are made](docs/readme_pictures.py)</sub>

## Install

You need 64-bit Windows 11 with current updates. An NVIDIA card with 8 GB of memory is recommended. Without one, models run on the processor and are much slower.

1. Download `Emancipated-Setup.exe` from [Releases](https://github.com/isaiahmbaldwin/Emancipated/releases) and double-click it. Check the source and signature or attestation before opening a download.
2. Press a letter to choose what to install:

| Choice | Includes | Download | Free space needed |
| --- | --- | ---: | ---: |
| A | All 8 local models and the voices | about 32 GB | 38 GB |
| B | Qwen3 8B and the voices | about 7 GB | 9 GB |
| C | The app only. Add models inside it later | about 1.5 GB | 3 GB |

3. The app opens by itself and shows **Connect your AI**. Press **Install** and then **Sign in** next to Claude or ChatGPT to use a plan you have, or close it and use the local models. It is in **Settings** later.

If you would rather not run an unsigned program, `Emancipated.zip` has the same files with a readable **Setup.cmd**.

If setup is interrupted, run it again and it continues. It installs for your Windows account only, in `%LOCALAPPDATA%\Programs\Emancipated`. Release packages include app-local Microsoft Visual C++ runtime libraries. No global Python installation, PATH changes or Rust compiler are required to run the packaged app.

**Is it safe?** Releases are built by [GitHub from this source](.github/workflows/release.yml). Setup gets the models and runtimes from their public sources and refuses any file whose SHA-256 does not match [assets.json](assets.json). The app is not code-signed, so Windows may say it does not recognize it. To check that a download was built here, run `gh attestation verify Emancipated-Setup.exe --repo isaiahmbaldwin/Emancipated`.

## Where models come from

- **On this PC.** Each model is a GGUF file in the `models` folder of the install. Open **Settings**, then **Manage models** to install one, install all, add any other GGUF from a file or link, or right-click one to remove it.
- **Claude and ChatGPT.** **Settings**, then **Connect Claude and ChatGPT** installs and signs in to the official programs, [Claude Code](https://claude.com/claude-code) and Codex. Their models then appear in the same menu. Emancipated starts that official program, which uses your own plan and limits. It never reads your sign-in. This is for personal use of your own plan. Each company's terms apply.
- **They are kept apart.** Local models run inside the app and contact nobody. A Claude or ChatGPT model gets only what you send to it, its own earlier answers in that chat, and tool results in Agent mode. It gets your name and what other Claude or ChatGPT chats learned about you, but never Incognito chats, exchanges with local models, or what a local model learned, unless you share that fact or note yourself.

## Use

Open **Emancipated** from Start. **Settings → Help** opens the guide. **Settings → General** offers Dark, Light and System. Use Ctrl+, to open Settings. Choose a model next to Effort in the message box, enter a prompt, and press Enter. Shift+Enter adds a line, Esc stops generation, and Ctrl+N starts a fresh chat in the current mode. Retry replaces the last answer using the current model and effort. Select a chat in the sidebar to resume it, or right-click it to rename or delete it. The model that answers first also names the chat. The logo opens a new chat. The microphone under the message box turns speech into text for you to check and send. Search covers titles, questions and replies.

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

## Memory and skills

With learning enabled, regular chats can save facts automatically. Project facts stay in the project, and local facts stay with local models. Review them or turn off learning under **Settings → Memory and skills**. Freebird uses manually approved local examples. It does not automatically replay old skills. Agent project notes and draft skills are separately opt-in. Incognito skips learning.

## Projects

A project groups chats that share context. Press **+** next to **Projects** in the sidebar, name it, and add instructions if you like. Its chats follow those instructions and can use what was said in the project's other chats: up to about 6,000 characters that best match the question for a local model, and up to 40,000 of the newest for Claude or ChatGPT. Claude and ChatGPT never get anything that was said to a local model. Right-click a chat to move it in or out. Deleting a project keeps its chats.

## Agent mode

Each chat has a **Chat / Agent** switch at the top. Chat mode is text only. In Agent mode the model can use tools on this PC: `run` (a Windows command), `read`, `write`, `list`, `cd`, `search` and `web`. Every step appears in the conversation with its result. The mode and working folder are saved with the chat. It starts in your home folder. Ask the agent to change folders if you want another one.

By default the agent asks before each command, file write, web search and page fetch, and before opening network (`\\server`) paths. The card shows the full command or file content. Choose **Approve**, **Deny** or **Always this session**, which lasts until you switch chats or close the app. **Settings** has an **Autonomous** option that never asks. A local model can delete or overwrite files by mistake, and a page it reads could mislead it, so keep confirmation on for anything you cannot undo.

`search` sends the query to DuckDuckGo's instant-answer API and, if that has nothing, to Wikipedia. `web` fetches an HTTPS page and keeps its text. Inference stays on this PC. Commands the agent runs can also go online by themselves. One request can take up to 16 steps, and older tool output is dropped to fit the 8,192-token context.

### Agent notebook

Under **Settings → Agent**, enable reviewed notes for the active project. Non-project chats have a separate scope. Approve a topic and one fact, preference, correction or task summary. Up to four matching notes (under 1,400 bytes combined) can accompany local Agent requests with confirmation enabled. The latest reviewed value for a topic replaces a conflicting one and marks older values stale. Review after 90 days. Edit, forget, reset the current scope or explicitly export a plaintext JSON copy to the Windows profile. Exports are outside vault protection. Avoid sensitive content.

Skills are reviewed patterns for summaries, comparisons and checklists. Choose the pattern that worked after a local task. **Use as draft** inserts text into an empty composer and never sends it. No commands, screen data or tool results are learned. This notebook is independent of regular chat memory. Private sessions, cloud requests and autonomous actions skip retrieval.

## Concurrent chat and local media preview

Switch regular chats during replies. Enter queues a follow-up and Shift+Enter inserts a newline. Send Now requests cancellation, keeps returned text and starts a new turn ahead of the queue. Stop clears that queue. Four regular streams and eight queued messages per chat bound memory use. Local inference runs serially. Calls, actions and private sessions stay in the foreground.

**Studio** lives in the sidebar (Ctrl+Shift+S). Finish active inference first. Chat releases its model before entering Studio. Leaving clears the media session. A hidden, short-lived Python process performs one local operation through pipes with bounded inputs and outputs. No Tk window, exposed service, account, or developer tools are needed.

On Windows 11 x64 choose **Set up runtime** in Studio, or enter a prompt and choose **Set up and generate**. Confirm the downloads after reviewing the license, sources and sizes. Setup reuses verified packages and proceeds to local generation if enough GPU memory remains. This optional download uses [Python 3.12.10 embedded](https://www.python.org/downloads/release/python-31210/) 34 pinned binary wheels from PyPI and the [official PyTorch CUDA 12.8 index](https://pytorch.org/get-started/previous-versions/), and the [stable-diffusion.cpp](https://github.com/leejet/stable-diffusion.cpp) engine from GitHub. Each file is checked against a SHA-256 digest before extraction. Allow 16 GiB free during installation. Runtime downloads total 3.6 GB, occupying about 7.8 GB installed. Model files are additional: 7.3 GB for Z-Image Turbo, 9.9 GB for FastWan, 16.6 GB for both. CUDA media generation needs an NVIDIA GPU with a compatible driver. Local text chat has a slower CPU fallback. Inference uses local safetensors without remote Python modules.

| Model | Total files | Defaults |
| --- | ---: | --- |
| [Z-Image Turbo](https://huggingface.co/Tongyi-MAI/Z-Image-Turbo) (default image) | 7.305 GB | 1024 square, 8 steps, Apache 2.0 |
| [FastWan 2.2 5B](https://huggingface.co/FastVideo/FastWan2.2-TI2V-5B-FullAttn-Diffusers) (default video) | 9.883 GB | 832 × 480, 81 frames at 24 fps, 3 steps, MP4, Apache 2.0 |
| [SD 1.5](https://huggingface.co/stable-diffusion-v1-5/stable-diffusion-v1-5) | 2.742 GB | 512 square, 18 steps |
| [AnimateDiff Lightning](https://huggingface.co/ByteDance/AnimateDiff-Lightning) | 3.650 GB including SD 1.5 | 384 × 256, 8 frames, 4 steps or optional 2-step adapter |
| [SD Turbo](https://huggingface.co/stabilityai/sd-turbo/blob/main/LICENSE.md) | 2.582 GB | 512 square, 1 text step, review noncommercial terms |

On an RTX 3070 Ti with 8 GB, an image takes about 50 seconds and a 3-second video about 70. Each result passes a local safety check before it is shown.

**Import model** adds your own image or video model from a `.gguf` or `.safetensors` file. Studio reads the type from the file and accepts Z-Image, Wan 2.2 5B (three-step versions such as FastWan), SDXL and SD 1.5. Z-Image and Wan files reuse the text encoder and decoder of the built-in model, and missing parts are downloaded. Other types and pickled `.ckpt` files are refused. The file is linked, or copied from another drive, and the original stays in place. **Withhold explicit results** is on unless you turn it off for that model. Even when it is off, Studio withholds sexual content that appears to involve a minor, and applies the full check to anything made from a reference image.

**Model files** lists revisions and checksums. Install, cancel or remove weights individually. Each video adapter adds 908 MB to SD 1.5. Removing the base disables both. Studio checks disk space and verifies files before use. CPU offloading needs system RAM. Allow at least 4200 MiB of free NVIDIA memory for images and 5200 MiB for video. Below 6000 MiB, video uses [sequential CPU offloading](https://huggingface.co/docs/diffusers/optimization/memory) with a 3 GiB PyTorch allocator cap. Other processes and driver allocations can still cause memory pressure.

**Reference** accepts a JPEG or PNG up to 24 MB and 16 megapixels. For animation the [video-to-video pipeline](https://huggingface.co/docs/diffusers/api/pipelines/animatediff) starts from a repeated still, so the first frame may change. Clear returns to text only. FastWan makes video straight from text, or animates a reference. For text-to-video with AnimateDiff, Studio first creates a checked SD 1.5 starting image in memory, then animates it. A supplied reference skips the first pass. A withheld image or clip ends the request. Export writes PNG, MP4 (FastWan) or GIF (AnimateDiff). Incognito starts on and requests capture exclusion. Both modes keep prompts, references and previews in memory only. Switching modes clears them. Interrupted model parts are removed at the next worker start. Incomplete runtime packages resume at package boundaries on retry. OS dialogs, paging, driver logs, clipboard, existing files and exports are outside this guarantee.

## Freebird

**Hands-free local chat** is off by default. In **Settings → Voice**, choose an installed local voice model and enable **Hands-free local chat when I open Freebird**. Opening Freebird from the sidebar or pressing Alt+B then starts the microphone. The setting persists. App startup alone never starts listening. Click the bird to end the session and return to setup. Turn off hands-free chat there for desktop mode.

Hands-free chat uses local Whisper recognition at pauses, then sends each completed phrase directly to the selected local text model. No Send click is needed. No transcript is displayed in the composer. Short replies stream into the Freebird card. The microphone ignores input during the response. Tap the microphone to stop listening, use Stop or Esc to cancel, or close the pill to end the session. The last two exchanges stay in session memory for follow-up questions. No chat log, speech playback, cloud connection, screen access or desktop action is part of hands-free chat. Nearby speech can still trigger a question. Mute in shared spaces.

The separate **Window reader** uses a Windows Graphics Capture frame stream for one explicitly selected window. It retains only the latest OCR result and skips duplicate frames. Pause or Stop ends capture. Only **Ask local** sends the current extracted text to a local model. No raw video is sent to the model.

### Desktop mode with hands-free chat off

Freebird starts local Whisper recognition at a pause. “Checking speech…” means recognition is in progress. Resuming speech cancels the tentative result. A confirmation still requires your click. **Settings → Voice** can suggest Brave for “open brace”, “start brace” or “launch brace”. This switch defaults to off. While idle, exact spoken launch requests for Brave, Notepad or Calculator display a confirmation locally. Choose Open to request a standard Windows installation or Cancel to discard. A missing application produces an error. Freebird cannot start in incognito.

**Freebird** in the sidebar or **Alt+B** in the focused window opens setup. Hold Alt to see shortcuts. Choose a provider and click **Start session** for a floating bar with the microphone off by default. You can opt into microphone use for that session in setup. Stop cancels the current task. Closing the bar restores your draft. Type or say a task and it works in your real apps: it looks at the screen, uses the mouse and keyboard, opens apps and sites, reads and writes files, and runs commands. Actions start as soon as the model has written each one. Keep talking while it works, and what you add is done next. It never speaks. It shows, tells and asks with arrows, circles and notes drawn on the screen.

In **Settings → Voice**, save, edit or reset vocabulary and optional examples. A line like **pasivity | Passivity | pass iv ity** changes one exact word in dictation and adjusts read-aloud pronunciation. A corrected Freebird command waits for review. Enable reviewed examples to use **calendar => prefer week view** for relevant local tasks. Plain preference lines apply generally. Keep secrets out. Examples are hints, never permissions. Incognito skips them. There is no retraining or automatic replay.

**Window Reader** is separate from **Start session**. Pick one window and start, pause or stop. [Windows Graphics Capture](https://learn.microsoft.com/en-us/windows/uwp/audio-video-camera/screen-capture) supplies a two-frame pool. Local OCR reads changed frames at 160–1600 ms intervals. Minimizing or resizing the target ends capture. Ask Local summarizes up to 4096 UTF-16 units with the selected local chat model without tools. Closing the reader discards the session.

Voice uses local recognition with a rolling five-second preview during longer utterances. Only the final transcript feeds the conversation. [OpenAI Realtime](https://platform.openai.com/docs/guides/realtime) and [Anthropic vision](https://docs.anthropic.com/en/docs/build-with-claude/vision) were reviewed for comparison. Neither powers local dictation or the reader. The table below describes the separate action agent.

| What runs it | Sees | Where data goes |
| --- | --- | --- |
| Claude Haiku, Sonnet or Opus | A picture after each step | Anthropic, through your own Claude Code sign-in |
| GPT-6.1 Terra or GPT-6.3 Astra | A picture after each step | OpenAI, through your own ChatGPT app sign-in |
| Any installed local model | The names of the controls in the active window | Nowhere |

The cloud choices start the official Claude Code or Codex program already installed on this PC and use its sign-in, so usage counts toward your plan's limits. Emancipated never reads those credentials. This is meant for your own use on your own plan. Local 8B models manage short tasks such as opening an app or pressing a few buttons, and often fail longer ones.

- **Approval** is needed before commands, file writes, web tools, sending, buying, deleting, installing, or closing a window you did not ask to close. Button names and the model's own judgment decide what counts, so a risky click can be missed. Freebird keeps confirmation enabled independently of Agent settings.
- **You come first.** Moving the mouse or typing pauses it. Esc twice within a second, STOP, or saying "stop" ends the task. Input hooks run only during a task and note the time of your input and the Esc key, never what you type.
- The conversation is gone when you leave. Personalization is saved manually. Freebird is off in Incognito.
- It cannot control programs running as administrator or the Windows permission screen, and it sees a picture per step, not live video.

### Repeating the offline Freebird checks

Run the normal Rust suite for session cancellation, corrections, reviewed examples, project separation and vault persistence. The optional speech benchmark uses a developer copy of the trusted packaged speech files in `dist/polished/runtime` and `dist/polished/models`, plus Python with Tk for a visible synthetic window. Neither a microphone nor a provider key is used. It synthesizes US and UK voices in memory, times CPU Whisper and simulates the pause before final dispatch. It displays a proposal and changes a label in a disposable test window only when it matches the expected action, then restores the label. No real app is opened by a spoken command. The figures exclude human approval time and model inference.

Run these commands in a fresh PowerShell session. The baseline uses the older audio context, decoding settings and pause duration with the same CPU constraint, transcript cleanup and intent parser for both runs. The longer set includes ambiguous and negative commands. Unset both variables for the short current set.

```powershell
cargo test --release --locked -j1
$env:EMANCIPATED_HELD_OUT = "1"
cargo test --release --locked -j1 --lib synthetic_app_review -- --ignored --nocapture
$env:EMANCIPATED_BASELINE = "1"
cargo test --release --locked -j1 --lib synthetic_app_review -- --ignored --nocapture
Remove-Item Env:EMANCIPATED_BASELINE, Env:EMANCIPATED_HELD_OUT
```

## Use it from other AI tools

For a read-only [Codex MCP](https://learn.chatgpt.com/docs/extend/mcp?surface=cli) connection, use the following optional entry in your Codex config.toml, updating the executable path to your local copy. Restart Codex and check that only `catalog_info` appears. The command accepts no tool arguments and returns only public built-in model names. It starts no listener, model, desktop controller or profile. [ChatGPT connectors](https://help.openai.com/en/articles/12584461-connecting-custom-mcp-servers-in-chatgpt) require a separate supported connection. This configuration stays on local stdio.

```toml
[mcp_servers.emancipated_catalog]
command = 'C:\Apps\Emancipated\emancipated-cli.exe'
args = ["mcp-catalog"]
enabled_tools = ["catalog_info"]
```

`emancipated-cli.exe mcp` is an [MCP](https://modelcontextprotocol.io) server on standard input and output, with no network port. **Settings** has buttons that add it to Claude Code and ChatGPT, or copy the setup for another tool. It offers `models`, `ask` (a local model), `screen`, `act` (mouse, keyboard, files, commands) and `freebird` (a whole task). Risky actions show a Windows Yes or No question unless you add `--auto`. A connected tool can see your screen, so add only tools you trust. The model is unloaded after three idle minutes. It loads separately from the app's own, so use one at a time on an 8 GB card.

## Calls

The phone at the top starts a phone-style conversation with any model. A dot fills the page and moves with whoever is talking. Replies are short and conversational, and start playing as soon as the first sentence is ready. Hanging up leaves the whole call in the chat.

- **Hands-free** keeps the microphone open during the call. It answers as soon as you finish a sentence and waits longer if you seem to be mid-thought. Talk over it, click the dot or press Esc to interrupt. A quick "yeah" or "okay" does not interrupt.
- **Push to talk** records only while you hold F2 or the button.
- Ten natural voices, American and British, are in **Settings** and on the call screen. Choosing one plays a sample.

Setup choices A and B include the speech models. Otherwise the first call downloads [Whisper base.en](https://huggingface.co/ggerganov/whisper.cpp) (148 MB) and [Kokoro 82M](https://huggingface.co/hexgrad/Kokoro-82M) (350 MB), both pinned by size and SHA-256. After that, calls work offline. Both run on the CPU, so they take no graphics memory from the chat model. Audio stays in memory and is never written to disk. Windows echo cancellation removes the voice of the app from the microphone. Interrupting is still most reliable with headphones. Calls use Quick effort. Agent approvals always need a click.

## Uncensored models

The three Uncensored models are community abliterated builds published by huihui_ai. Their weights were edited to suppress refusals, for security research on systems you own or are authorized to test. The app adds no content filter to any chat model. Studio checks images and video as described [above](#concurrent-chat-and-local-media-preview). Abliteration greatly reduces refusals but does not guarantee none, and it can lower accuracy. These builds have no safety tuning to fall back on, so check their output before running it.

## Model manager

Open **Settings**, then **Manage models**, or click the current model in the message box. The full setup includes eight models. Two more, Qwen2.5 1.5B and Qwen2.5 7B, can be installed there. Catalog models are fixed releases checked by SHA-256. **Add a model** takes any GGUF file or link and cannot check it, so add only files you trust.

1. Choose **Install +** on an available model in a regular session.
2. Choose **Local file** to select the matching GGUF on disk, or **Download** to request that release from the Ollama registry. The download uses Windows curl over HTTPS and shares your IP address and the requested file identifier with the registry and its distribution hosts. Chat content is never supplied to curl.
3. Leave the app open until the size and SHA-256 checks finish. Choose **Select** to use the model. Insufficient disk space, a different quantization or a corrupted file will prevent installation.

Installed models work without internet access. Incognito only shows installed choices. Normal and incognito sessions use the same model weights and separate message histories.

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
- **Memory** includes a user-edited note shared with regular requests. Keep secrets out of shared notes. Clearing the note does not remove earlier chats or learned facts. Review learned facts separately in Settings.
- **Incognito** (the crossed-out eye at the top right) uses a separate in-memory conversation and ignores saved notes and chats. Copy and Cut are disabled in this mode. Starting a new chat, exiting the mode or closing the app discards that session. The app requests [Windows capture exclusion](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-setwindowdisplayaffinity) in this mode. There is no guarantee against other screen capture tools, page files, crash dumps, keyloggers, administrators or software running as you. Agent actions in incognito are not logged by the app, but the files they write, the commands they run and the sites they contact are outside its control. A second instance or an unreadable vault causes a temporary-only session.
- The interface renders text without fetching remote content. There is no telemetry or automatic updates, and no online inference unless you choose a Claude or ChatGPT model, which then receives those messages and, in Freebird, your screen. Model output is acted on only in Agent mode and Freebird. Normal-mode clipboard copies can be retained or synced by Windows. Review Windows settings and backup policies as appropriate. File deletion is not secure erasure.
- Model files, executable dependencies, build outputs and local data are excluded from Git. The setup scripts contact public distribution services for downloads. No chat data is needed for setup. Treat the install folder and source of native libraries and weights as trusted. Do not replace them with unverified files.

## Build from source

Use Windows x64, a recent Rust stable MSVC toolchain, Visual Studio C++ Build Tools with the Windows SDK, and PowerShell. For GPU acceleration use a CUDA 13.5 compatible NVIDIA driver. Allow roughly 37 GB of free space plus build caches, more when hard links are unavailable. Tested on an RTX 3070 Ti with 8 GB VRAM.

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

The smoke test loads the eight bundled models and requires CUDA. The separate ignored download_and_verify test fetches a temporary 0.99 GB file and removes it after verification. Close the installed app before reinstalling. If the app is still running, the installer renames the old program so that session continues, and the next start uses the new one. To uninstall, close the app and remove the install folder and its shortcuts. The separate local data folder contains your history. Preserve it if you want to keep the chats.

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

[Archivo](fonts/archivo-OFL.txt) and [Inter](fonts/inter-OFL.txt) are embedded under the SIL Open Font License. Their static weights were made from the variable fonts. Cascadia Mono is read from the local Windows font directory when available.

## License

Emancipated is under the [MIT License](LICENSE). Models, runtimes and fonts keep their own licenses, linked above. Check a model's license before commercial use.

To report a security problem, use **Report a vulnerability** on the repository's Security tab rather than a public issue.


### Building a local Windows package

Build the release binaries in a licensed Windows x64 Visual Studio 2022 environment with the release CRT and OpenMP redistributables available. Run **package.ps1** with PowerShell 7 after the locked release build. The script packages an allowlist, verifies Microsoft signatures, includes third-party notices and checks the appended archive. Use a fresh output folder per build. See [Microsoft redistribution terms](https://learn.microsoft.com/en-us/visualstudio/releases/2022/redistribution). The outline glyphs come from [Lucide](https://lucide.dev/license), lucide-static 0.468.0 under ISC and MIT. See fonts/lucide-LICENSE.txt. Model and optional media package files are downloaded separately and retain their own licenses.

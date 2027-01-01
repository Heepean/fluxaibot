# FluxAiBot — Local AI Hub

FluxAiBot is a desktop application for Windows 10/11 x64 and Linux x86_64 with a Windows 11-style interface for running local GGUF models and `.strata` packs (Strata Terminal is supported in the Windows build) and exposing its active model, models from a running Ollama server, and loaded LM Studio models through one loopback-only OpenAI-compatible API gateway.

## Interface languages

The interface supports English, Russian, Ukrainian, Spanish, Simplified Chinese, German, French, Brazilian Portuguese, Japanese, and Arabic. By default, FluxAiBot follows the Windows language; you can choose another language in **Settings → Interface language**. Your choice is saved on this device. Unsupported Windows languages fall back to English. Core navigation, labels, statuses, and controls are localized; some technical messages and text supplied by other applications may remain in their original language.

![FluxAiBot app icon](docs/screenshots/icon.png)

![FluxAiBot model catalog](docs/screenshots/fluxaibot.png)

![FluxAiBot built-in chat](docs/screenshots/chat.png)

[Download the latest release](https://github.com/Heepean/fluxaibot/releases/latest) — portable EXE, installer, and SHA-256 checksums.

## Getting started

1. Start FluxAiBot.
2. If `C:\Users\<name>\Ai-me` exists, FluxAiBot selects and scans it automatically.
3. Use **LM Studio** to list and load models, or use installed Ollama models through the unified gateway.
4. Use **Models** to run one selected GGUF through the built-in llama.cpp runtime, then open **Chat** to talk to it directly in FluxAiBot without another client.
5. In **LM Studio**, copy the OpenCode provider snippet for the unified gateway. Its persistent FluxAiBot token routes requests to built-in, Ollama, and loaded LM Studio models.

See the [Russian user guide](docs/USER_GUIDE_RU.md), the [Linux guide](docs/LINUX_RU.md) and [v1.3.3 release notes](docs/RELEASE_NOTES_v1.3.3.md) for installation, model selection, long-context tuning, GPU behavior, API setup, and limitations.

On Windows, run `Publish-to-GitHub.bat` to push the prepared source and release. If needed, it opens the official browser sign-in before publishing to [GitHub Releases](https://github.com/Heepean/fluxaibot/releases).

The portable application is distributed as a single EXE; the installer is a separate NSIS setup EXE. The verified `llama-server` runtime is embedded in the application and extracted to `%LOCALAPPDATA%\\FluxAiBot\\runtime` on first use. The application does not include a GGUF model. Model files remain in the folder you choose. The last successfully scanned model folder is saved in the local application database and restored on the next launch; use **Scan** to refresh its model list. The API gateway listens on `127.0.0.1:12345`; the bundled model runtime listens on `127.0.0.1:12346`.

Scanning reads directory entries, model metadata and the GGUF header (architecture and declared context); it does not hash multi-gigabyte model files. Before launch, the selected model's size and modification timestamp are checked against the scan. Files named `mmproj-*.gguf` are multimodal projector sidecars, not standalone language models. Select the main model GGUF to start inference; projector files are detected but cannot be launched separately.

The runtime prefers an available CUDA device, then Vulkan, and finally CPU. GPU runs request automatic layer offload and llama.cpp memory fitting; if a GPU runtime fails readiness, FluxAiBot reports the reason and tries the next backend. The active backend and device are shown in status. From 64k context upward, FluxAiBot enables q8_0 KV-cache quantization and requests Flash Attention automatically (the runtime may disable Flash Attention if the backend does not support it); the KV-cache precision can be overridden in **Models → Context**. Weights are loaded with `--load-mode none` for contexts of 128k and above or when free memory is tight, which keeps the SSD out of inference; short contexts with plenty of headroom keep the faster `mmap` mode. If memory is tight, FluxAiBot first tries a leaner KV cache, then reduces the context and reports the effective value read from the runtime. Vulkan inference and 256k context have been verified on an AMD Radeon RX 7700 XT. The bundled CUDA binary is the previous validated 0.9.0 build; new architectures on NVIDIA are attempted through Vulkan, and CUDA inference still requires validation on NVIDIA hardware.

## Download models from Hugging Face

The **Download AI** tab searches Hugging Face for public, non-gated text-generation repositories tagged GGUF. Search results show available GGUF files and complete shard sets, licensing metadata when supplied, file-size filters, and a memory suitability estimate based on available RAM plus the preferred GPU's available VRAM. The estimate is approximate (GGUF size × 1.5 + 1 GiB); it does not benchmark inference speed or guarantee a model will load. Check the author's model card and license before downloading.

Downloads go to the last selected model library folder, or `%LOCALAPPDATA%\FluxAiBot\models` if none has been selected. They are staged in a temporary directory, checked against Hub-reported file size and LFS SHA-256 when available, and moved into the library only after all selected files pass verification. Downloads can be cancelled; a running model must be stopped first. Authentication-gated/private models and `mmproj` projector files are not offered.

The purpose filter heuristically distinguishes coding-focused models from general chat models using repository names and Hub tags. Image and video inference are not supported by the current runtime/UI and are not offered as runnable catalog categories.

## API

The implemented model endpoints are:

- `GET /health`
- `GET /v1/models`
- `POST /v1/chat/completions`
- `GET /hub/v1/capabilities`
- `GET /hub/v1/status`

Model endpoints require an `Authorization: Bearer YOUR_TOKEN` header. Get the current token in the desktop app. Use a model ID returned by `GET /v1/models`.

```python
import openai

client = openai.OpenAI(
    base_url="http://127.0.0.1:12345/v1",
    api_key="<token copied from FluxAiBot>",
)

models = client.models.list()
model_id = models.data[0].id
response = client.chat.completions.create(
    model=model_id,
    messages=[{"role": "user", "content": "Привет!"}],
)
print(response.choices[0].message.content)
```

The FluxAiBot gateway currently implements OpenAI Chat Completions only. It does not claim support for OpenAI Responses or Anthropic Messages. LM Studio is managed through its documented CLI. The OpenCode provider snippet is manual; configuration changes and end-to-end tool-call behavior are not verified.

## Runtime and data

- Target: Windows 10/11 x64.
- The bundled CPU and Vulkan `llama-server` 1.1.0 (llama.cpp) are verified against `src-tauri/resources/runtime-manifest.json` before launch. The CUDA binary remains the validated 0.9.0 build (`cuda_legacy`); new architectures on NVIDIA fall back to the updated Vulkan runtime. The runtime is started with the persistent FluxAiBot API key, its built-in web UI is disabled, and only loopback clients holding that token can use it.
- GGUF LoRA adapters (`general.type = adapter`) stored next to a model with the same architecture are applied automatically with `--lora`; adapter files are not listed as standalone models. Qwen4-family models launch with their built-in MTP drafter (`--spec-type draft-mtp --spec-draft-n-max 2`), `low` reasoning effort and the Swift Qwen4 sampling defaults (temperature 1.0, top_p 0.95, top_k 20, min_p 0). Verified with Swift-Qwen4-35B-A3B Q4_K_M plus the Multilingual-Fix LoRA on an RX 7700 XT 12 GB / 16 GB RAM system; the model stays memory-bound there (Q4_K_M is 32.8 GiB), so a first answer is slower until the page cache is warm.
- Portable builds and the NSIS installer contain the runtime inside the main application executable; only the runtime copy extracted to `%LOCALAPPDATA%` is needed to launch it.
- Application data and SQLite storage are kept under `%LOCALAPPDATA%\FluxAiBot`.
- The gateway binds only to loopback; it is not exposed to the LAN.

Run `.\build-release.ps1` from PowerShell to create a timestamped release directory in `dist` containing `FluxAiBot-portable.exe` and `FluxAiBot-setup.exe`.

## Troubleshooting

If a model fails to reach readiness, FluxAiBot reports the runtime's health response and a bounded set of startup error messages. These diagnostics are kept in memory only and are collected only before the model is ready; prompts and generated responses are not recorded. If the error says a CLIP model cannot be used as the main model, select the language model GGUF instead of an `mmproj` projector file.

## Project layout

- `src-tauri/` — Rust/Tauri backend, runtime management, API gateway, and integration discovery.
- `ui/index.html` and `ui/app.js` — desktop interface.
- `docs/COMPATIBILITY_SPIKE.md` — integration compatibility notes and verification limits.

# Compatibility spike

Research date: 2026-11-30. Product behavior and vendor documentation can change; re-check the linked sources before shipping.

## Local environment

| App | Detected version | Notes |
|---|---|---|
| LM Studio | GUI version not verified; `lms --version` reports CLI commit `dcefd5a` | Model inventory is available; six local GGUFs are listed. Server reports running on port 1234; no model is loaded. |
| Claude Code | Not detected | No version available for native Windows or WSL testing. |
| Codex | Not detected | No version available for OSS workflow testing. |
| VS Code | 1.145.2 | Detected through `code --version`. |
| OpenCode | Not detected | No version available for provider/config testing. |
| Bionic | Not detected | Separate product from LM Studio; no version available. |
| llama.cpp `llama-server` | Bundled CPU/Vulkan build 1.1.0, source commit `171527522610996f5f0acf12334e185156ca8f44`; CUDA binary remains 0.9.0 (`cuda_legacy`) | CPU/Vulkan are built locally from the official upstream source and support Inkling 2 (`inkling2_loop`), Qwen3.x and current GGUF architectures. SHA-256 is recorded in `src-tauri/resources/runtime-manifest.json`; no vendor Authenticode signature is available for these locally built binaries. New architectures on NVIDIA are tried on Vulkan first/after the legacy CUDA loader rejects them. |

## Compatibility matrix

The matrix separates documented vendor paths from paths implemented and end-to-end verified by this application. No integration currently has an end-to-end pass result.

| Target | Documented path and relevant schema | Current assessment |
|---|---|---|
| LM Studio | `lms` CLI (`lms ls --llm --json`, `lms ps --json`, `lms load`, `lms unload`, `lms server start/status`) and local HTTP APIs. OpenAI-compatible endpoints include `/v1/models`, `/v1/chat/completions`, and `/v1/responses`. | Partial: CLI model inventory, estimate-before-load, selected model load/unload, and localhost server startup are implemented. Server requires an LM Studio API token in this environment. No model was loaded or completion tested during this change. |
| Claude Code | Anthropic Messages API at `/v1/messages`; documented environment variables include `ANTHROPIC_BASE_URL`, `ANTHROPIC_AUTH_TOKEN`, and `CLAUDE_CODE_ATTRIBUTION_HEADER`. | Not integrated: the bundled gateway does not implement Anthropic Messages. App not installed; no live test. |
| Codex | LM Studio documents `codex --oss` against its `/v1/responses` endpoint, with optional `-m <model-id>`. | Not integrated: the bundled gateway does not implement Responses and FluxAiBot does not configure Codex. App not installed. |
| VS Code | The Language Models editor provides a Custom Endpoint workflow; the selected API format and model capabilities determine compatibility. This does not replace Copilot features such as local inline completions. | Detection only. Custom Endpoint setup, chat, streaming, and tool calls are not verified; no feature is reported as supported by FluxAiBot. |
| OpenCode | Current provider config is JSON/JSONC (`opencode.json` or `opencode.jsonc`). A custom provider uses `providers.<id>` with `name`, `env`, `package`, `settings.baseURL`, and `models`. | Partial: FluxAiBot generates a manual LM Studio provider snippet for currently loaded models. It does not edit user config. OpenCode is not installed; no request is verified. |
| Bionic (LM Studio) | The Bionic model picker documents local models, LM Studio Secure Cloud, and remote models through LM Link. | No documented arbitrary third-party model endpoint or external config API found. FluxAiBot cannot claim an automatic connection. App not installed. |
| Ollama | Ollama documents an OpenAI-compatible server API, including `/v1/chat/completions`; its examples configure OpenAI clients to call Ollama at `http://localhost:11434/v1/`. | Ollama is documented as an inference server/API provider, not as a client that can be configured to consume FluxAiBot. FluxAiBot does not currently delegate inference to Ollama. |
| Comfy Desktop | Comfy documents Comfy MCP for connecting supported AI agents to ComfyUI workflows. The in-app Comfy Agent is generally available in Cloud; local support for Comfy Desktop is documented as coming soon. | The documented Comfy integration is MCP/workflow tooling, not a configurable LLM endpoint. FluxAiBot does not implement MCP; automatic model connection is unsupported. |

## Official sources

All sources below were checked on 2026-11-15.

| Target | Official documentation |
|---|---|
| LM Studio | [CLI](https://lmstudio.ai/docs/cli), [lms import](https://lmstudio.ai/docs/cli/local-models/import), [lms load](https://lmstudio.ai/docs/cli/local-models/load), [lms ls](https://lmstudio.ai/docs/cli/local-models/ls), [lms ps](https://lmstudio.ai/docs/cli/local-models/ps), [server](https://lmstudio.ai/docs/developer/core/server), [authentication](https://lmstudio.ai/docs/developer/core/authentication), [OpenAI-compatible APIs](https://lmstudio.ai/docs/developer/openai-compat) |
| Claude Code | [LM Studio integration](https://lmstudio.ai/docs/integrations/claude-code), [Anthropic gateway documentation](https://code.claude.com/docs/en/llm-gateway) |
| Codex | [LM Studio integration](https://lmstudio.ai/docs/integrations/codex), [Responses API compatibility](https://lmstudio.ai/docs/developer/openai-compat/responses) |
| VS Code | [Language models and custom endpoints](https://code.visualstudio.com/docs/agent-customization/language-models), [Language Model API](https://code.visualstudio.com/api/extension-guides/ai/language-model) |
| OpenCode | [Providers and custom provider configuration](https://opencode.ai/docs/providers) |
| Bionic (LM Studio) | [Product overview](https://lmstudio.ai/docs/bionic), [model selection](https://lmstudio.ai/docs/bionic/models), [LM Link API](https://lmstudio.ai/docs/developer/core/lmlink) |
| Ollama | [OpenAI-compatible API](https://docs.ollama.com/api/openai-compatibility) |
| Comfy Desktop | [Comfy MCP](https://docs.comfy.org/agent-tools/mcp), [Comfy Agent availability](https://docs.comfy.org/agent-tools/in-app-agent) |
| Hugging Face model hub | [Hub REST API](https://huggingface.co/docs/hub/api), [Download files](https://huggingface.co/docs/huggingface_hub/guides/download) |

## Hugging Face model catalog

| Integration | Documented API/config | Current assessment |
|---|---|---|
| Hugging Face public GGUF search and download | `GET https://huggingface.co/api/models?filter=gguf&pipeline_tag=text-generation`; repository metadata from `/api/models/{repo_id}?blobs=true`; files from `/resolve/{revision}/{path}`. Public requests only; no token or gated-access bypass. | Implemented in the **Download AI** tab, including GGUF variant/shard selection, size and RAM filters, cancellable staged downloads, and size/SHA-256 verification when LFS metadata provides a digest. A successful full-size model download and inference have not been verified in this environment. |

The official [llama.cpp v1.1.0 release](https://github.com/ggml-org/llama.cpp/releases/tag/v1.1.0) adds the Inkling 2 family and is the source baseline for this update. Its GitHub release metadata contains `nightly-tag.txt` rather than a Windows runtime binary or a per-asset checksum/signature. FluxAiBot therefore builds `llama-server` locally from the pinned official source and records the resulting SHA-256 in the runtime manifest. The build is reproducible from that commit with MSVC 19.44, CMake 4.4, Vulkan SDK 1.4.363 and CUDA 13.5.

## Verification gates

No pass result should be shown until the corresponding live test has passed on a recorded app/runtime version.

1. **Passed:** bundle source-built CPU/Vulkan `llama-server` 1.1.0 from the pinned official commit; verify its recorded SHA-256 before launch. The locally built executable has no Authenticode signature.
2. Launch a known small GGUF and verify readiness, `/v1/models`, a real non-streaming request, SSE streaming, cancellation, and clean stop.
3. Verify gateway authentication and error behavior; ensure a request with no active model returns an error rather than generated placeholder text.
4. Test Claude Messages and Codex Responses protocol contracts, including streaming and tools, against exact installed versions before advertising those integrations.
5. Test OpenCode provider config round-trip in a temporary profile, preserving unrelated keys and removing only the Hub-owned provider.
6. Complete the documented VS Code Custom Endpoint flow and test actual chat/tool behavior; keep inline completion support separate.
7. Test `lms` CLI lifecycle without terminating a server not started by Hub. Treat Bionic as manual for arbitrary endpoints.

## Verified in this environment

- Bundled Vulkan runtime 1.1.0 starts Qwen3.8-9B Q6_K at 8k, 64k and 256k, completes an authenticated `/v1/chat/completions` request, and stops cleanly (ignored E2E test with `FLUXAIBOT_E2E_MODEL_DIR`).
- The same runtime starts Inkling-2-Mini-UD-IQ2_XXS and returns a chat completion. 256k for Inkling does not fit on this 16 GB RAM + 12 GB VRAM PC; startup fails with a memory error and the app falls back to lower contexts.
- OpenAI tool calling returns a real `tool_calls` result with Qwen3.8.
- CUDA inference is not verified because this PC has an AMD GPU.

## Remaining blocker

Integration adapters still perform detection only; Claude Messages, Codex Responses and automatic third-party config are not implemented. Vision/mmproj launch and image/video generation are outside the current runtime UI.

# Local API Contract

Default URL: `http://127.0.0.1:<port>`. Port default 12345, configurable. Authentication: Bearer token required by default for clients that support it; adapter-specific auth behavior documented.

The gateway API token is persisted in the FluxAiBot local database and remains stable across application restarts. Client applications use this same token regardless of whether a model is served by FluxAiBot, Ollama, or LM Studio.

## Endpoints
- `GET /health` — process health only.
- `GET /v1/models` — active FluxAiBot model, models returned by a running Ollama server, and loaded LM Studio models. Built-in model entries include `context_length`, matching the configured llama.cpp runtime context.
- `POST /v1/chat/completions` — OpenAI chat subset; streaming SSE, routed by model ID to its local backend.
- `POST /v1/responses` — only after full Responses protocol implementation.
- `POST /v1/messages` — Anthropic Messages compatibility only after full implementation.
- `GET /hub/v1/capabilities` — Hub capability document.
- `GET /hub/v1/status` — runtime and model state, no secrets.
- `POST /mcp` — authenticated, localhost-only MCP Streamable HTTP endpoint for project memory tools.

## Model IDs
Built-in FluxAiBot model IDs remain unchanged. The stable `fluxaibot:active` alias always routes to the currently active built-in model. Ollama IDs use `ollama:<ollama-model-name>` and LM Studio IDs use `lmstudio:<loaded-model-id>`. These IDs route requests to their loopback-only backends.

The built-in GGUF runtime defaults to 8192 context tokens. Configurable presets are 8192, 32768, 65536, 131072, 200000, 262144 and 1000000 tokens. The selected value is passed to llama.cpp at startup and persisted locally. The 1000000-token preset is accepted only when the GGUF metadata declares a `*.context_length` of at least 1000000. From 65536 tokens upward the `auto` KV-cache policy uses q8_0 KV cache and requests Flash Attention; the user can force f16, q8_0 or q4_0. On memory-allocation failures the runtime first tries a leaner KV cache, then lower contexts down to 2048 tokens, without changing the saved preference. The effective context is read from the runtime `/props` endpoint after readiness and reported by `/v1/models` and `/hub/v1/status`; the requested context is never reported as if it were verified. A model-memory estimate above currently available RAM plus the largest single GPU's free VRAM produces a warning, not an unconditional rejection, because llama.cpp can offload and use mmap. Runtime chooses `--load-mode none` for 128k+ contexts and tight memory so weights are read directly into CPU/GPU buffers and the Windows file cache cannot cause sustained SSD reads during inference; short contexts with headroom use mmap, which measured faster. The effective mode is reported by `/hub/v1/status` as `runtime_load_mode`. If the model exceeds 80% of available memory, only mmap can be attempted and the status warning calls out possible SSD pressure. CPU weight repacking is disabled on CPU fallback; these modes do not make insufficient system RAM or disk space sufficient.

For the built-in GGUF runtime, the gateway combines leading `system` and `developer` instructions and consecutive simple `user`/`assistant` text messages to accommodate strict model chat templates. Tool calls and tool results are preserved. Requests that require an unsafe merge are rejected with `chat_messages_must_alternate`; Ollama and LM Studio requests are forwarded unchanged.

The MCP endpoint exposes `memory_search` and `memory_store`. Entries are stored in the local SQLite database and isolated by exact project key. Search returns matching notes only; it does not place the complete store in model context or automatically import chat transcripts.

## Errors
Every error includes `error.type`, `error.code`, `error.message`, `request_id`. Do not include filesystem paths or secrets unless diagnostics explicitly export them with user consent.

## Compatibility policy
An endpoint is not considered supported because the HTTP route exists. It must pass protocol conformance tests for required request fields, response fields, streaming, stop/cancel, tool calls and error behavior.

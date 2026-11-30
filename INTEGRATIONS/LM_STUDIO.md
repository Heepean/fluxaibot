# LM Studio integration

## Official capabilities
LM Studio provides the `lms` CLI and a local server. Documented commands include server start/status/stop and model load/unload operations (exact arguments are version-dependent). Its OpenAI-compatible endpoints include `/v1/models`, `/v1/responses`, `/v1/chat/completions`, `/v1/completions` and `/v1/embeddings`; it also documents an Anthropic-compatible Messages endpoint.

## Hub implementation
- Detect `lms` via PATH and documented installation locations; resolve the executable and query its version/help rather than assuming an install path.
- The **LM Studio** tab lists models from `lms ls --llm --json`, shows loaded models from `lms ps --json`, and can load or unload a selected model through documented CLI commands.
- `lms load --estimate-only` runs before loading. LM Studio remains responsible for resource guardrails; FluxAiBot does not promise that multiple models fit in memory.
- If the server is stopped, start it bound to `127.0.0.1`. Never stop a server on app exit or unload every model implicitly.
- In LM Studio-managed mode, use documented CLI/API only. Do not read its private database or modify internal model registry.
- Check whether LM Studio's server is already running before starting anything. Never kill a process just because its port is occupied.
- Reconcile loaded model IDs with actual `/v1/models` output.
- Respect LM Studio authentication and bind settings.
- The FluxAiBot gateway routes OpenAI Chat Completions requests to currently loaded LM Studio models using `lmstudio:<model-id>` IDs. The gateway authenticates clients with its persistent FluxAiBot token; if LM Studio server authentication is enabled, set `LMSTUDIO_API_KEY` in the FluxAiBot process environment for upstream requests.
- The OpenCode snippet targets the shared FluxAiBot gateway, so it uses the same bearer token for built-in, running Ollama, and loaded LM Studio models.

## Status
**Partial.** CLI discovery, model inventory, estimation, load/unload commands, and gateway routing are implemented. A real model completion has not been verified by this change.

## Official documentation
- https://lmstudio.ai/docs/cli
- https://lmstudio.ai/docs/developer/core/server
- https://lmstudio.ai/docs/developer/openai-compat
- https://lmstudio.ai/docs/developer/openai-compat/responses

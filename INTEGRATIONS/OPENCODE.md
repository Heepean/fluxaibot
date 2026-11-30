# OpenCode integration

## Confirmed documented route
OpenCode supports custom providers and local runtimes, including LM Studio and llama.cpp. Its current provider documentation describes provider IDs, model IDs, runtime packages, base URLs and API-compatible provider packages. The exact config schema has evolved; the adapter must follow the schema for the detected OpenCode version rather than blindly writing a sample from an older guide.

## Hub implementation
- Detect OpenCode executable, version, install method and active config path.
- Retrieve/validate the schema associated with that version using an official or bundled, version-pinned schema. Do not rely on online fetch at every startup.
- Prefer JSONC-aware parsing when comments are allowed. Preserve comments and unrelated keys; if the parser cannot preserve them safely, present a snippet/manual action rather than rewriting the whole file.
- Add a Hub-owned provider key only; do not replace the user's selected provider/model. Use the model id actually returned by `GET /v1/models`.
- Choose provider runtime package based on protocol: Chat Completions-compatible or Responses-compatible. Never use the wrong package merely because both are “OpenAI-like”.
- Add a model capability declaration only after probing tool calling, context and supported modalities.
- Backup, diff, atomic write, schema validation, launch verification and rollback are mandatory.

The overview and LM Studio tab generate an OpenCode provider fragment for every model exposed by the FluxAiBot gateway: the active built-in model, models from a running Ollama server, and loaded LM Studio models. The stable `fluxaibot:active` entry follows the current built-in model when it changes. Built-in model entries include the configured runtime context limit so OpenCode does not rely on a guessed provider default; stop and restart the model after changing context, then copy the refreshed fragment. The fragment uses `@opencode/ai/providers/openai-compatible` and the loopback gateway URL. It also registers the project-memory MCP server at `http://127.0.0.1:12345/mcp`. The copied fragment includes the persistent FluxAiBot token; keep the resulting config private. The user manually merges it with `opencode.json` or `opencode.jsonc`, preserving other providers and MCP servers.

The MCP tools `memory_search` and `memory_store` keep notes in FluxAiBot's local SQLite database, separated by the exact project/workspace key. Ask OpenCode to search project memory at the start of work and store concise decisions or progress for later sessions. This is retrieval-based external memory, not a one-million-token model context: only matching notes are returned. The server does not ingest conversations automatically; tool-using behavior depends on the selected model's function-calling support. Never save credentials or secrets.

For FluxAiBot's built-in gateway, use `http://127.0.0.1:12345/v1` and the API token shown on the **API Gateway** tab. The token is stored in FluxAiBot's local database and remains stable across restarts. If an existing config returns `401`, replace its old token once using the refreshed provider fragment.

The built-in GGUF runtime defaults to an 8k context for lower memory use. Users can select 32k, 64k, 128k or 200k before starting the model. These are requested runtime limits, not guarantees: the model architecture, llama.cpp support and available system/GPU memory determine whether they work. Do not advertise a higher OpenCode context limit than the runtime was started with.

## Status
**Partial.** The unified gateway route and provider fragment are implemented. End-to-end requests against each installed backend and OpenCode still require runtime verification on the target machine.

## Official documentation
- https://opencode.ai/docs/providers

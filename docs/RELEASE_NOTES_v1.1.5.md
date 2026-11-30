# FluxAiBot v1.1.5

## Unified local API gateway

- The gateway exposes the active built-in FluxAiBot model, models from a running Ollama server, and loaded LM Studio models through one OpenAI-compatible API.
- Ollama models use `ollama:<model-name>` IDs; LM Studio models use `lmstudio:<model-id>`.
- One persistent FluxAiBot bearer token authenticates clients such as OpenCode. LM Studio's optional upstream API key can be provided through `LMSTUDIO_API_KEY`.
- The OpenCode provider snippet now targets the shared FluxAiBot gateway and includes the models returned by its authenticated model catalog.

## Verification

- Token stability, Ollama model routing, gateway authentication, and existing chat forwarding are covered by tests.
- End-to-end inference depends on the local backend servers and loaded models.

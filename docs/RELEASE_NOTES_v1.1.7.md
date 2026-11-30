# FluxAiBot v1.1.7

## Context size controls

- Added persistent context presets for the built-in GGUF runtime: 8k (default), 32k, 64k, 128k and 200k tokens.
- The selected limit is passed to llama.cpp when a model starts. Stop the active model before changing the setting; the new limit applies on the next launch.
- The gateway exposes the configured context size for the built-in model, and generated OpenCode model entries use that value rather than a guessed default.
- Larger contexts require more memory and model/runtime support; they can be slow or fail to start on low-memory devices.
- Added an authenticated local MCP project-memory service with project-isolated search and note storage. OpenCode config snippets connect to it; this is retrieval-based external memory, not a one-million-token active model context.

## Verification

- Rust tests and frontend syntax checks passed.
- Release artifacts include a portable executable and NSIS installer with SHA-256 checksums.

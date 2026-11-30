# FluxAiBot v1.1.2

## Features

- Added LM Studio model inventory using the documented `lms` CLI, including server status and loaded-model visibility.
- Added resource estimation before model load and per-model load/unload controls. Multiple LM Studio models can remain loaded; LM Studio applies its own resource guardrails.
- Starts the LM Studio API server on loopback only when it is stopped. Existing servers are not stopped automatically.
- Selects and scans `C:\Users\<name>\Ai-me` on first launch when that folder exists.
- Added a manual OpenCode provider snippet for currently loaded LM Studio models. The API key remains in the user's environment and OpenCode configuration is not modified automatically.
- OpenCode tool calling is not declared or verified; test each model before using it as an agent.

## Limitations

- The built-in llama.cpp runtime still runs one model at a time; concurrent models are managed by LM Studio.
- LM Studio model load and unload actions were not executed as part of this release build. A real OpenCode request and tool-call roundtrip were not verified; OpenCode was not installed in the build environment.
- LM Studio authentication must be configured by the user in the OpenCode process environment as `LMSTUDIO_API_KEY`.

## Verification

- `cargo test --lib`
- Read-only LM Studio CLI status integration test
- `node --check ui/app.js`
- `node --check ui/i18n.js`
- `cargo fmt --all -- --check`
- `cargo clippy --all-targets --all-features -- -D warnings`
- Fresh portable executable and NSIS setup build from the current source

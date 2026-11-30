# UI Specification

## Navigation
- Dashboard
- Chat
- Models
- Runtime
- Integrations
- Profiles
- Diagnostics
- Settings

## Chat
Built-in client for the active FluxAiBot model. Sends OpenAI Chat Completions requests to the loopback gateway with the persistent token; streams `content` and shows `reasoning_content` separately. Stop cancels the HTTP stream. History stays in window memory only and is cleared by **New chat**. Chat is disabled unless the runtime state is `ready`. No tool execution is performed by this page.

## Dashboard
Show selected model, backend, runtime state, API endpoint, context, estimated RAM/VRAM, actual process state, and quick Start/Stop.
No fabricated live GPU metrics. If telemetry source is unavailable, show “Unavailable”.

## Models
List discovered GGUF with file size, quantization if parseable, architecture, context metadata and hash status. Actions: Add folder, Refresh, Inspect, Select. Delete is out of scope for MVP.

## Integrations
Cards for Claude Code, Codex, VS Code, OpenCode, LM Studio, Bionic. Each card displays detected version, integration mode, protocol requirement, current state, last verification time, Connect/Repair/Disconnect.
Connect All must show a review screen with per-app changes before apply.

## Profiles
Save runtime + model + integration selections. Switching profile requires clear explanation of runtime restart and config impact.

## Diagnostics
Structured checks, logs, copy diagnostic bundle. Redact secrets, usernames and model paths by default. Export raw logs only with consent.

## UX
- Dark/light theme.
- Keyboard accessible.
- Clear progress and cancellation.
- No blocking dialogs for routine operations.
- Error messages include code, explanation and next step.
- Never show green success state before verification.

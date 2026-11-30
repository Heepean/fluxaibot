# FluxAiBot v1.1.6

## Easier setup and model switching

- The overview now provides a short OpenCode quick-start flow, a live count of models available through the gateway, and direct links to the GGUF library and LM Studio controls.
- The OpenCode provider configuration is generated from the live gateway model catalog and can be copied from the overview.
- Added the stable `fluxaibot:active` model ID. OpenCode can keep using this entry when the active GGUF model changes; the gateway resolves it to the currently running FluxAiBot model.

## Verification

- OpenCode CLI successfully completed a request using the current FluxAiBot model.
- The model-alias routing and UI syntax are covered by targeted validation.

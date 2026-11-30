# FluxAiBot v1.1.3

## Fixes

- Detects OpenCode Desktop installations when the `opencode` CLI is not on `PATH`, using its versioned CLI under `%APPDATA%\ai.opencode.desktop\cli` or the desktop executable under `%LOCALAPPDATA%\Programs\ai.opencode.desktop`.
- Prefers the most recently modified bundled OpenCode CLI when multiple versions are installed.

## Verification

- OpenCode process and installation paths were verified on Windows.
- Unit tests cover versioned CLI and desktop executable path discovery.

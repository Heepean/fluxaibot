# FluxAiBot v1.1.4

## Fixes

- LM Studio load errors now include diagnostics from both CLI output streams, including the underlying error after progress updates.
- Terminal control sequences are removed and long progress logs are reduced to their latest lines in error messages.

## Verification

- Tests cover errors emitted on stderr alongside progress on stdout.
- Tests cover terminal-control cleanup and limiting long diagnostics.

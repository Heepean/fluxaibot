# FluxAiBot 1.3.3 — Linux x86_64 (CachyOS / Arch)

- Первая сборка FluxAiBot для Linux x86_64: Tauri 2 + WebKitGTK 4.1. Поставляется как `FluxAiBot_1.3.3_x86_64.AppImage`, обычный исполняемый файл `FluxAiBot-linux-x64` и `SHA256SUMS-linux.txt`.
- В Linux-сборку встроены CPU- и Vulkan-`llama-server`, собранные из закреплённого источника llama.cpp `8387d233…` (та же версия, что в Windows-сборке 1.3.2). SHA-256 встроенных исполняемых файлов проверяется перед извлечением.
- Пути Linux: данные и настройки — `$XDG_DATA_HOME/FluxAiBot` или `~/.local/share/FluxAiBot`; модели остаются в выбранных папках, по умолчанию предлагается `~/Ai-me`. Шлюз и runtime по-прежнему слушают только loopback (`127.0.0.1:12345` и `127.0.0.1:12346`).
- На Linux доступны CPU и Vulkan (RADV и другие Vulkan-драйверы). CUDA-сборка Linux пока не поставляется.
- `.strata`-пакеты и Strata Terminal в этой Linux-сборке не поддерживаются; используйте GGUF. Windows-функции и Windows-установщик не затронуты.
- Windows-артефакты версии 1.3.3 включают все возможности 1.3.2 (Strata, LoRA, Qwen4 MTP, новая иконка) и пересобраны с тем же исходным кодом.

Подробности установки на CachyOS / Arch: [`LINUX_RU.md`](LINUX_RU.md).

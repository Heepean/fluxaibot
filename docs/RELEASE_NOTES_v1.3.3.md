# FluxAiBot 1.3.3 — Linux x86_64 (CachyOS / Arch)

- Первая сборка FluxAiBot для Linux x86_64: Tauri 2 + WebKitGTK 4.1. Поставляется как `FluxAiBot_1.3.3_x86_64.AppImage`, обычный исполняемый файл `FluxAiBot-linux-x64` и `SHA256SUMS-linux.txt`.
- В Linux-сборку встроены CPU- и Vulkan-`llama-server`, собранные из закреплённого источника llama.cpp `8387d233…` (та же версия, что в Windows-сборке 1.3.2). SHA-256 встроенных исполняемых файлов проверяется перед извлечением.
- Пути Linux: данные и настройки — `$XDG_DATA_HOME/FluxAiBot` или `~/.local/share/FluxAiBot`; модели остаются в выбранных папках, по умолчанию предлагается `~/Ai-me`. Шлюз и runtime по-прежнему слушают только loopback (`127.0.0.1:12345` и `127.0.0.1:12346`).
- На Linux доступны CPU и Vulkan (RADV и другие Vulkan-драйверы). CUDA-сборка Linux пока не поставляется.
- `.strata`-пакеты и Strata Terminal в этой Linux-сборке не поддерживаются; используйте GGUF. Windows-функции и Windows-установщик не затронуты.
- Windows-артефакты версии 1.3.3 включают все возможности 1.3.2 (Strata, LoRA, Qwen4 MTP, новая иконка) и пересобраны с тем же исходным кодом.

## Проверено

- GitHub Actions на Ubuntu 24.04: форматирование, clippy с `-D warnings`, тесты Rust, сборка AppImage и smoke-тест с проверкой `/health`.
- CachyOS (HP Laptop 15-db1xxx, kernel 7.4.0-3-cachyos, Ryzen 7 3700U, Radeon Vega 10): приложение запущено из Linux-сборки, окно открылось, `http://127.0.0.1:12345/health` вернул `{"status":"ok"}`.
- На CachyOS через интерфейс запущена небольшая тестовая модель Qwen2.5-0.5B-Instruct-Q4_K_M: `runtime_state=ready`, `runtime_backend=vulkan`, устройство `AMD Radeon Vega 10 Graphics`, контекст 8192, KV f16, mmap.
- Запрос `/v1/chat/completions` вернул HTTP 200 и русский ответ; 1.28 с, prompt 161.9 ток/с, генерация 37.5 ток/с (модель 0.5B — это smoke-тест интеграции, а не показатель для больших моделей).

![FluxAiBot 1.3.3 на CachyOS](screenshots/linux-cachyos.png)

Подробности установки на CachyOS / Arch: [`LINUX_RU.md`](LINUX_RU.md).

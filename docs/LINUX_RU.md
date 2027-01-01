# FluxAiBot на Linux x86_64 (CachyOS / Arch)

## Что скачать

Из [GitHub Release v1.3.3](https://github.com/Heepean/fluxaibot/releases/tag/v1.3.3):

- `FluxAiBot_1.3.3_x86_64.AppImage` — обычная Linux-сборка (портативный AppImage);
- `FluxAiBot-linux-x64` — то же приложение одним исполняемым файлом без AppImage-обёртки;
- `SHA256SUMS-linux.txt` — контрольные суммы.

## Что установить в CachyOS / Arch

В CachyOS обычно уже стоят GTK, Vulkan-драйвер и WebKit. Если приложению не хватает библиотек, установите их:

```bash
sudo pacman -S --needed webkit2gtk-4.1 gtk3 libappindicator librsvg xdotool openssl vulkan-icd-loader vulkan-radeon
```

Для видеокарт NVIDIA нужен их Vulkan-драйвер; CUDA-сборка Linux в 1.3.3 не входит — приложение использует Vulkan, а при его отсутствии CPU.

## Запуск

```bash
chmod +x FluxAiBot_1.3.3_x86_64.AppImage
./FluxAiBot_1.3.3_x86_64.AppImage
```

Если AppImage не запускается из-за отсутствующего FUSE, используйте:

```bash
./FluxAiBot_1.3.3_x86_64.AppImage --appimage-extract-and-run
```

или обычный бинарник из архива:

```bash
chmod +x FluxAiBot-linux-x64
./FluxAiBot-linux-x64
```

Данные и настройки хранятся в `$XDG_DATA_HOME/FluxAiBot` (обычно `~/.local/share/FluxAiBot`), а не в `%LOCALAPPDATA%`. Модели остаются в выбранной пользователем папке. На первом запуске приложение предлагает `~/Ai-me`, если эта папка существует.

## Модели

1. Откройте вкладку **Модели**, выберите папку с GGUF-файлами и нажмите **Сканировать**.
2. Выберите модель и нажмите **Запустить**.
3. Приложение проверит GPU через Vulkan и предложит доступные backend-ы; CPU остаётся запасным вариантом. Если видеокарта занята или Vulkan недоступен, попробуйте меньший контекст или CPU.

`.strata`-пакеты в Linux-сборке не запускаются (Strata Terminal в этой версии поддерживается только в Windows-сборке). Используйте обычные GGUF-модели. Windows-папка с моделями и Windows-база настроек не переносятся напрямую — скопируйте GGUF-файлы в Linux-раздел и отсканируйте их заново.

## Проверка

- GitHub Actions Ubuntu 24.04: `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, тесты библиотеки, сборка AppImage и smoke-тест запуска с проверкой `/health`.
- CachyOS x86_64, HP Laptop 15-db1xxx (kernel 7.4.0-3-cachyos), AMD Ryzen 7 3700U, Radeon Vega 10 (RADV Vulkan), 16 ГБ ОЗУ: окно FluxAiBot открылось, локальный шлюз ответил на `/health`, через интерфейс запущена Qwen2.5-0.5B-Instruct-Q4_K_M с `runtime_backend=vulkan` и `AMD Radeon Vega 10 Graphics`. Запрос `/v1/chat/completions` прошёл (HTTP 200, русский ответ, prompt 161.9 ток/с, генерация 37.5 ток/с на этой маленькой модели).

![FluxAiBot 1.3.3 на CachyOS](screenshots/linux-cachyos.png)

## Сборка из исходников

```bash
sudo pacman -S --needed webkit2gtk-4.1 base-devel curl wget file openssl appmenu-gtk-module libappindicator librsvg xdotool ninja rust cargo nodejs npm
npm install -g @tauri-apps/cli@2.12.4
git clone https://github.com/Heepean/fluxaibot.git
cd fluxaibot
tauri build --bundles appimage
```

Артефакт появится в `src-tauri/target/release/bundle/appimage/`. Готовые Linux-бинари llama.cpp, встроенные в приложение, собираются workflow `.github/workflows/linux-runtime.yml` из закреплённого коммита; их SHA-256 записан в `src-tauri/resources/runtime-manifest-linux.json`.

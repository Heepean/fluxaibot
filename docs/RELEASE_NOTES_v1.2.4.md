# FluxAiBot 1.2.4 — видео и изображения (Diffusion Studio)

## Главное

- Добавлен второй встроенный движок **stable-diffusion.cpp** (Vulkan, статическая сборка). Он запускает diffusion-GGUF, которые не умеет llama.cpp:
  - **Wan 2.1 / Wan 2.2** (video)
  - **LTX-2.3 / LTX-2.5** (video)
  - FLUX, SD/SDXL, Qwen-Image, Z-Image и другие image-модели
- Новая вкладка **«Видео и фото»**. Кнопка **«Открыть Video Studio»** запускает локальный `sd-server` на `127.0.0.1:12347` и открывает встроенное окно Studio.
- **Упрощённый Video Studio для Wan 2.2:** один промпт, три пресета («Быстро», «Баланс», «Качество») и одна кнопка «Сгенерировать видео». Модель Wan, UMT5 и VAE определяются автоматически; промпт уже заполнен примером, так что можно запустить генерацию сразу.
- **10 языков в Video Studio:** English, русский, украинский, español, 中文, Deutsch, français, português, 日本語, العربية. Язык берётся из настроек FluxAiBot и переключается в самом окне Studio.
- Результат выводится как **WebM** с проигрыванием прямо в окне и кнопкой скачивания. Папка моделей подставляется автоматически.
- Проверено на этом ПК:
  - **Wan2.2-TI2V-5B Q8_0 + UMT5 Q4_K_M + wan2.2_vae** — видео 320×480, 9 кадров, 4 шага, ~35 секунд.
  - **LTX-2.3 22B Distilled 1.1 Q2_K + Gemma 3 12B Q4_K_M + connectors + video/audio VAE** — видео 256×384, 9 кадров, 4 шага, ~28 секунд сэмплинга (с offload на CPU).
  - Генерация также проверена через HTTP API Studio (`/sdcpp/v1/vid_gen`), задание завершилось со статусом `completed`.
- Sidecar-файлы скачаны в `C:\Users\Admin\Ai-me`:
  - `text_encoders/umt5-xxl-encoder-Q4_K_M.gguf`, `gemma-3-12b-it-Q4_K_M.gguf`, `ltx-2.3-22b-distilled_embeddings_connectors.safetensors`;
  - `vae/wan2.2_vae.safetensors`, `ltx-2.3-22b-distilled_video_vae.safetensors`, `ltx-2.3-22b-distilled_audio_vae.safetensors`;
  - diffusion-модели перенесены в `diffusion_models/`.
- Новый runtime llama.cpp 1.1.1-dev с поддержкой Qwen4 (`qwen4exp`) сохранён из 1.2.3; иконка и интерфейс Windows 11 также сохранены.

## Ограничения

- Diffusion Studio — отдельный движок; это не чат и не llama.cpp. Модель, text encoder и VAE должны быть совместимы с выбранным рецептом.
- На 16 ГБ ОЗУ + 12 ГБ VRAM LTX-2.3 22B Q2 + Gemma 3 12B работает очень медленно и может требовать offload; Wan 5B работает существенно быстрее.
- Генерация видео — длительная операция; не закрывайте окно Studio во время генерации.
- CUDA-бинарник llama.cpp остаётся legacy 0.9.0; diffusion-движок использует Vulkan.

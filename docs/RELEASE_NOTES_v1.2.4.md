# FluxAiBot 1.2.4 — видео и изображения (Diffusion Studio)

## Главное

- Добавлен второй встроенный движок **stable-diffusion.cpp** (Vulkan, статическая сборка). Он запускает diffusion-GGUF, которые не умеет llama.cpp:
  - **Wan 2.1 / Wan 2.2** (video)
  - **LTX-2.3 / LTX-2.5** (video)
  - FLUX, SD/SDXL, Qwen-Image, Z-Image и другие image-модели
- Новая вкладка **«Видео и фото»**. Кнопка **«Открыть Video Studio»** запускает локальный `sd-server` на `127.0.0.1:12347` и открывает встроенное окно Studio с выбором модели, text encoder, VAE, промптом и параметрами генерации.
- Модели и sidecar-файлы выбираются в Studio. Папка моделей подставляется автоматически; результаты сохраняются в `%LOCALAPPDATA%\FluxAiBot\media`.
- Проверено на этом ПК: **Wan2.2-TI2V-5B Q8_0 + UMT5 Q4_K_M + wan2.2_vae** сгенерировал видео 320×480, 9 кадров, 4 шага за ~35 секунд.
- Для Wan 2.2 sidecar-файлы уже скачаны в `C:\Users\Admin\Ai-me\text_encoders` и `C:\Users\Admin\Ai-me\vae`. Для LTX 2.3 скачиваются Gemma 3 12B, connectors, video VAE и audio VAE.
- Новый runtime llama.cpp 1.1.1-dev с поддержкой Qwen4 (`qwen4exp`) сохранён из 1.2.3; иконка и интерфейс Windows 11 также сохранены.

## Ограничения

- Diffusion Studio — отдельный движок; это не чат и не llama.cpp. Модель, text encoder и VAE должны быть совместимы с выбранным рецептом.
- На 16 ГБ ОЗУ + 12 ГБ VRAM LTX-2.3 22B Q2 + Gemma 3 12B работает очень медленно и может требовать offload; Wan 5B работает существенно быстрее.
- Генерация видео — длительная операция; не закрывайте окно Studio во время генерации.
- CUDA-бинарник llama.cpp остаётся legacy 0.9.0; diffusion-движок использует Vulkan.

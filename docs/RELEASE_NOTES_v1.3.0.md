# FluxAiBot 1.3.0 — Video Studio удалён

- Удалена вкладка **«Видео и фото»**, встроенный `sd-server`, страница Video Studio и все команды управления diffusion-движком.
- Из приложения удалены проверки diffusion-моделей и CTA «Открыть Video Studio».
- Модели для видеостудии удалены с диска: `diffusion_models`, `text_encoders`, `vae` (VACE, UMT5, Wan VAE).
- Установщик и portable стали меньше; осталась только текстовая часть: llama.cpp CPU/Vulkan/CUDA, чат, API, работа с GGUF.
- Модели Qwen, Inkling и остальные текстовые GGUF не затронуты.

Следующий этап — подключение Strata как локального текстового backend через её OpenAI-совместимый API. Это не входит в 1.3.0.

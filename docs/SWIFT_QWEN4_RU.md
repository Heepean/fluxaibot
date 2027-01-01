# Swift-Qwen4-35B-A3B Compact v3 (Strata) в FluxAiBot (RU)

## Файлы

Папка: `C:\Users\Admin\Ai-me\Swift-Qwen4-Strata-Compact\`

| Файл | Размер | SHA-256 сверен |
|---|---:|---|
| `Swift-Qwen4-35B-A3B-Compact-v3-Multilingual-Fix.strata` | 14.21 GiB | да (`544bb91d…e7a8d9`) |
| `Qwen4-35B-A3B-PLE-Q4.gguf` | 10.73 GiB | да (`2d98fe1c…da2c60`) |
| `Qwen4-35B-A3B-MTP.strata` | 0.35 GiB | да (`33251c4b…632248`) |
| `tokenizer/` (`tokenizer.json`, `tokenizer_config.json`, `tiktoken.model`, `chat_template.jinja`, `generation_config.json`) | ~17 MiB | да, по `SHA256SUMS.txt` |

Сверка с `SHA256SUMS.txt` репозитория `CreeJee/Swift-Qwen4-35B-A3B-Multilingual-Fix-Strata` прошла для всех файлов. Multilingual-Fix встроен в сам `.strata`-пак; отдельный LoRA для Strata не нужен.

Старая GGUF-версия Q4_K_M (`Swift-Qwen4-35B-A3B-Q4_K_M-*.gguf`, `qwen4-35b-a3b-multilingual-fix.gguf`, `mmproj-BF16.gguf`) удалена из `C:\Users\Admin\Ai-me` после загрузки, проверки SHA и первого успешного запуска нового пакета.

## Что нужно

- FluxAiBot 1.3.2 или новее: `D:\fluxaibot\dist\release-20261226-174353\FluxAiBot-portable.exe` (или установщик `FluxAiBot-setup.exe` из той же папки); этот пакет также запускается в FluxAiBot 1.3.3.
- Strata Terminal в `%LOCALAPPDATA%\Strata\terminal\current` (установлен, версия 0.2.40, Control 0.1.96).
- Движок Strata 0.1.94 `windows-x86_64-hip` и отдельный shape-engine Qwen4 (q4_lite) 0.1.94. Они устанавливаются командами `strata update` и первым запуском Qwen4; FluxAiBot сам их не скачивает, но использует уже установленные.

## Запуск через FluxAiBot

1. Запустите `D:\fluxaibot\dist\release-20261226-174353\FluxAiBot-portable.exe`.
2. Вкладка **Модели** → при необходимости **Сканировать** папку `C:\Users\Admin\Ai-me`.
3. Выберите `Swift-Qwen4-35B-A3B-Compact-v3-Multilingual-Fix.strata` (подпись `Strata`) и нажмите **Запустить**.
4. Первый запуск (подготовка: конвертация плотной части в GGUF, упаковка экспертов, установка shape-engine) занимает ~3,5 минуты; повторный запуск — ~66 секунд, остановка — ~3 секунды.
5. Приложение запускает Strata с параметрами:
   `strata launch --model-path <файл> --context <контекст> --kv <int8|q4_0|fp16> --drafting mtp --vision off --port 12346 --access local --api-key <токен FluxAiBot> --save-preset "FluxAiBot <id>" --restart --yes --no-tui`.
   Флаги `--family`/`--model` для пользовательского файла не передаются: иначе Strata ищет своё каноническое имя `Qwen4-35B-A3B-Compact.strata` и не находит его.
6. Сервер Strata слушает `127.0.0.1:12346`, шлюз FluxAiBot — `127.0.0.1:12345`. Встроенный чат и API работают как с GGUF-моделью.

## Замеры на этом ПК

Конфигурация: AMD Radeon RX 7700 XT 12 ГБ, Ryzen 5 7500F, 16 ГБ DDR5, Windows 11, Strata HIP, контекст 64K, KV int8, MTP включён, `reasoning_effort=low` через API:

- первый запрос после загрузки: генерация **~25–27 tok/s**, чтение промпта ~35–44 tok/s;
- после прогрева: генерация **до 42.2 tok/s**, кэшированный короткий промпт — 89 tok/s (`prompt_n=4`, 37 токенов из кэша);
- MTP-драфтер: принято 25–27 из 32–34 черновиков в замерах;
- ответы на русском, без китайских вставок; иногда в reasoning встречается английский.
- Встроенный чат (потоковый режим, стандартный `reasoning_effort=high` у Strata) проверен через тот же шлюз: ответ на русском приходит, поток работает.

## 1M контекст и ограничения

- При 1M и KV int8 запуск не проходит: только KV-кэш на 1M требует **~11.6 GiB VRAM**, и карте не хватает памяти под expert cache (Ошибка Strata: нужны ещё сотни МиБ VRAM).
- При 1M и KV **q4_0** модель запускается, но на коротком русском промпте скорость составляет **~3.2 tok/s** на первом ответе и **~8.3 tok/s** после прогрева — это далеко от 30–100 tok/s.
- Поэтому оставлен быстрый режим **64K / int8** (как в видео автора). На 16 ГБ ОЗУ + 12 ГБ VRAM миллион токенов не является практичным режимом; для него нужно больше памяти (ОЗУ/VRAM).
- Если нужен другой контекст/KV: остановите модель, выберите контекст и KV-кэш в интерфейсе, запустите снова. Учитывайте, что при 1M даже с q4_0 скорость падает.

## Старая версия

Старые Q4_K_M-файлы и LoRA удалены. Если захотите вернуться к GGUF-версии, её нужно снова скачать из `ukisai/Swift-Qwen4-35B-A3B-GGUF` и `LPFchan/Qwen4-35B-A3B-Multilingual-Fix-LoRA`; автоматическое подключение LoRA в FluxAiBot сохранено.

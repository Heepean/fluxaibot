const TauriAPI = {
    async invoke(command, args = {}) {
        const invoke = window.__TAURI__?.core?.invoke;
        if (!invoke) {
            throw new Error('Команды доступны только в настольном приложении FluxAiBot.');
        }
        return invoke(command, args);
    }
};

const app = {
    currentSection: 'dashboard',
    modelsFolder: '',
    models: [],
    lmStudio: null,
    lmStudioBusy: false,
    openCodeModels: null,
    openCodeConfigRequest: 0,
    status: null,
    statusRequest: null,
    messageTimer: null,
    heartbeat: null,
    hubModels: [],
    hubDownloadPoll: null,
    mediaStatus: null,
    chat: {
        messages: [],
        busy: false,
        controller: null,
        discard: false
    },

    async init() {
        window.FluxAiBotI18n.init();
        this.setupNavigation();
        this.setupActions();
        this.setupModelSearch();
        this.applyTheme(this.getSavedTheme());
        this.addLog('Интерфейс FluxAiBot запущен.');
        await Promise.all([
            this.loadStatus(),
            this.loadIntegrations(),
            this.loadLmStudioStatus(),
            this.loadMediaStatus()
        ]);
        if (this.modelsFolder) await this.scanModels();
        this.startHeartbeat();
    },

    setupNavigation() {
        document.querySelectorAll('.nav-item[data-section]').forEach(button => {
            button.addEventListener('click', () => this.navigateTo(button.dataset.section));
        });
    },

    setupActions() {
        document.addEventListener('click', event => {
            const button = event.target.closest('[data-action]');
            if (!button) return;
            if (button.tagName === 'A') event.preventDefault();
            this.handleAction(button.dataset.action, button);
        });

        document.getElementById('theme-select').addEventListener('change', event => {
            this.applyTheme(event.target.value);
        });
        document.getElementById('language-select').addEventListener('change', event => {
            try {
                window.FluxAiBotI18n.setLanguage(event.target.value);
            } catch (error) {
                this.showMessage(`Не удалось сохранить язык интерфейса: ${this.errorMessage(error)}`);
            }
        });
        document.getElementById('runtime-context-select').addEventListener('change', event => {
            this.setRuntimeContextTokens(Number(event.target.value));
        });
        document.getElementById('runtime-kv-select').addEventListener('change', event => {
            this.setRuntimeKvCache(event.target.value);
        });
        document.getElementById('hub-search').addEventListener('keydown', event => {
            if (event.key === 'Enter') this.searchHubModels();
        });
        document.getElementById('hub-recommended-only').addEventListener('change', () => {
            this.renderHubModels();
        });
        document.getElementById('hub-purpose-filter').addEventListener('change', () => {
            this.renderHubModels();
        });
        document.getElementById('chat-form').addEventListener('submit', event => {
            event.preventDefault();
            this.sendChatMessage();
        });
        document.getElementById('chat-stop').addEventListener('click', () => this.stopChatMessage());
        document.getElementById('chat-input').addEventListener('keydown', event => {
            if (event.key === 'Enter' && !event.shiftKey) {
                event.preventDefault();
                this.sendChatMessage();
            }
        });
    },

    setupModelSearch() {
        document.getElementById('model-search').addEventListener('input', () => {
            this.renderModels(this.models);
        });
    },

    handleAction(action, button) {
        const actions = {
            'go-dashboard': () => this.navigateTo('dashboard'),
            'go-models': () => this.navigateTo('models'),
            'go-lmstudio': () => this.navigateTo('lm-studio'),
            'go-gateway': () => this.navigateTo('gateway'),
            'refresh': () => this.refresh(),
            'refresh-ai-models': () => this.refreshAiModels(),
            'refresh-integrations': () => this.loadIntegrations(),
            'refresh-lmstudio': () => this.loadLmStudioStatus(),
            'load-lmstudio-model': () => this.loadLmStudioModel(button.dataset.modelKey),
            'unload-lmstudio-model': () => this.unloadLmStudioModel(button.dataset.modelKey),
            'copy-opencode-config': () => this.copyOpenCodeConfig(),
            'select-folder': () => this.selectModelsFolder(),
            'scan-models': () => this.scanModels(),
            'search-hub-models': () => this.searchHubModels(),
            'download-recommended-model': () => this.downloadRecommendedModel(button),
            'download-hub-model': () => this.downloadHubModel(button),
            'cancel-hub-download': () => this.cancelHubDownload(),
            'start-model': () => this.startModel(button.dataset.modelId, button),
            'switch-model': () => this.switchModel(button.dataset.modelId, button),
            'stop-runtime': () => this.stopRuntime(button),
            'copy-url': () => this.copyUrl(),
            'toggle-token': () => this.toggleToken(),
            'copy-token': () => this.copyToken(),
            'save-settings': () => this.saveSettings(),
            'collect-diagnostics': () => this.collectDiagnostics(),
            'clear-log': () => this.clearLog(),
            'clear-chat': () => this.clearChat(),
            'open-media-studio': () => this.openMediaStudio(),
            'stop-media-studio': () => this.stopMediaStudio()
        };
        const handler = actions[action];
        if (handler) handler();
    },

    navigateTo(section) {
        const target = document.getElementById(section);
        if (!target || !target.classList.contains('section')) return;
        if (section !== 'gateway') this.hideToken();
        this.currentSection = section;

        document.querySelectorAll('.nav-item[data-section]').forEach(button => {
            const active = button.dataset.section === section;
            button.classList.toggle('is-active', active);
            if (active) button.setAttribute('aria-current', 'page');
            else button.removeAttribute('aria-current');
        });
        document.querySelectorAll('.section').forEach(page => {
            const active = page === target;
            page.hidden = !active;
            page.classList.toggle('is-active', active);
        });
        const pageTitle = document.getElementById('page-title');
        if (pageTitle) pageTitle.textContent = target.dataset.pageTitle;
        document.querySelector('.main-content').scrollTop = 0;
    },

    async refresh() {
        await Promise.all([
            this.loadStatus(),
            this.loadIntegrations(),
            this.loadLmStudioStatus(),
            this.loadMediaStatus()
        ]);
        this.addLog('Состояние приложения обновлено.');
    },

    async refreshAiModels() {
        await Promise.all([this.loadStatus(), this.loadLmStudioStatus()]);
    },

    showMessage(message, type = 'error') {
        const element = document.getElementById('app-message');
        window.clearTimeout(this.messageTimer);
        element.textContent = message
            ? window.FluxAiBotI18n.translate(message)
            : '';
        element.className = message ? `app-message ${type}` : 'app-message';
        element.hidden = !message;
        if (message && type === 'success') {
            this.messageTimer = window.setTimeout(() => {
                element.hidden = true;
            }, 4200);
        }
    },

    async loadStatus() {
        if (this.statusRequest) return this.statusRequest;
        this.statusRequest = (async () => {
            try {
                const data = await TauriAPI.invoke('get_status');
                this.status = data;
                this.updateStatus(data);
                return data;
            } catch (error) {
                this.showMessage(`Не удалось получить состояние приложения: ${this.errorMessage(error)}`);
                this.updateConnectionStatus(false, 'Недоступен');
                return null;
            } finally {
                this.statusRequest = null;
            }
        })();
        return this.statusRequest;
    },

    updateStatus(data) {
        const runtimeState = String(data.runtime_state || 'stopped').toLowerCase();
        const labels = {
            ready: 'Запущена',
            starting: 'Запуск…',
            loading: 'Загрузка…',
            stopping: 'Остановка…',
            failed: 'Ошибка',
            stopped: 'Остановлена'
        };
        const hints = {
            ready: 'Принимает локальные запросы',
            starting: 'Подготовка runtime',
            loading: 'Загрузка весов модели',
            stopping: 'Завершение runtime',
            failed: 'Нужна проверка ошибки',
            stopped: 'Готова к запуску'
        };
        const activeModel = data.active_model?.display_name || 'Модель не выбрана';
        const apiUrl = data.api_url ? new URL(data.api_url) : null;
        const port = apiUrl?.port || '—';
        const gatewayRunning = Boolean(data.gateway_running);
        const stateLabel = labels[runtimeState] || runtimeState;

        document.getElementById('stat-runtime').textContent = stateLabel;
        document.getElementById('runtime-state-hint').textContent = hints[runtimeState] || 'Состояние обновлено';
        document.getElementById('stat-models').textContent = String(data.model_count ?? this.models.length);
        document.getElementById('nav-model-count').textContent = String(data.model_count ?? this.models.length);
        document.getElementById('stat-port').textContent = port;
        document.getElementById('gateway-port').textContent = port;
        document.getElementById('active-model').textContent = activeModel;
        document.getElementById('data-dir').textContent = data.data_dir || 'Недоступно';
        document.getElementById('folder-path').textContent = data.models_folder || this.modelsFolder || 'Не выбрана';
        document.getElementById('gateway-url').textContent = data.api_url || 'Недоступно';
        document.getElementById('gateway-url-input').value = data.api_url || '';
        document.getElementById('runtime-error').textContent = data.runtime_error || '';
        document.getElementById('runtime-warning').textContent = data.runtime_warning
            ? String(data.runtime_warning)
                .split('\n')
                .map(line => window.FluxAiBotI18n.translate(line))
                .join('\n')
            : '';
        document.getElementById('gateway-error').textContent = data.gateway_error || '';
        const contextSelect = document.getElementById('runtime-context-select');
        if (contextSelect) {
            const configuredContext = String(data.runtime_context_tokens || 8192);
            if (contextSelect.value !== configuredContext) contextSelect.value = configuredContext;
            contextSelect.disabled = !['stopped', 'failed'].includes(runtimeState);
        }
        const kvSelect = document.getElementById('runtime-kv-select');
        if (kvSelect) {
            const configuredKv = String(data.runtime_kv_cache || 'auto');
            if (kvSelect.value !== configuredKv) kvSelect.value = configuredKv;
            kvSelect.disabled = !['stopped', 'failed'].includes(runtimeState);
        }
        const contextDetail = document.getElementById('runtime-context-detail');
        if (contextDetail) {
            const configuredContext = Number(data.runtime_context_tokens || 8192);
            const effectiveContext = Number(data.runtime_effective_context_tokens || 0);
            const effectiveKv = data.runtime_effective_kv_cache || data.runtime_kv_cache || 'auto';
            const loadMode = data.runtime_load_mode ? ` · ${data.runtime_load_mode}` : '';
            if (['ready', 'loading', 'starting'].includes(runtimeState) && effectiveContext > 0) {
                const template = effectiveContext < configuredContext
                    ? 'Фактический контекст: {{context}} · KV {{kv}} (запрошено {{requested}}; контекст уменьшен из-за памяти).'
                    : 'Фактический контекст: {{context}} · KV {{kv}}.';
                contextDetail.textContent = window.FluxAiBotI18n.translate(template)
                    .replace('{{context}}', this.formatContextTokens(effectiveContext))
                    .replace('{{requested}}', this.formatContextTokens(configuredContext))
                    .replace('{{kv}}', effectiveKv) + loadMode;
            } else {
                contextDetail.textContent = window.FluxAiBotI18n.translate(
                    'Будет применено при запуске: {{context}} · KV {{kv}}.'
                )
                    .replace('{{context}}', this.formatContextTokens(configuredContext))
                    .replace('{{kv}}', data.runtime_kv_cache || 'auto');
            }
        }
        document.getElementById('runtime-summary').textContent = this.runtimeSummary(
            runtimeState,
            activeModel,
            data.runtime_backend,
            data.compute_device
        );
        this.modelsFolder = data.models_folder || this.modelsFolder;

        this.updateRuntimeIndicator(runtimeState);
        this.updateConnectionStatus(gatewayRunning, gatewayRunning ? 'Работает' : 'Недоступен');
        this.updateRuntimeControls(runtimeState);
        this.updateChatControls(runtimeState, data);
        if (this.models.length) this.renderModels(this.models);
    },

    runtimeSummary(state, modelName, backend, device) {
        if (state === 'ready') {
            if (backend && device?.name) {
                return window.FluxAiBotI18n.translate(
                    '{{model}} запущена и готова принимать локальные запросы. Режим: {{backend}} · {{device}}.'
                )
                    .replace('{{model}}', modelName)
                    .replace('{{backend}}', backend.toUpperCase())
                    .replace('{{device}}', device.name);
            }
            return window.FluxAiBotI18n.translate(
                '{{model}} запущена и готова принимать локальные запросы.'
            ).replace('{{model}}', modelName);
        }
        if (state === 'starting' || state === 'loading') return window.FluxAiBotI18n.translate('Подождите, пока runtime подготовит модель.');
        if (state === 'stopping') return window.FluxAiBotI18n.translate('Runtime завершает работу.');
        if (state === 'failed') return window.FluxAiBotI18n.translate('Не удалось запустить модель. Подробности указаны в сообщении об ошибке.');
        return window.FluxAiBotI18n.translate('Выберите GGUF-файл и запустите его, чтобы начать работу.');
    },

    updateRuntimeIndicator(state) {
        const dot = document.getElementById('status-dot');
        const label = document.getElementById('status-text');
        const status = state === 'ready'
            ? 'online'
            : ['starting', 'loading', 'stopping'].includes(state)
                ? 'loading'
                : state === 'failed' ? 'error' : 'offline';
        const labels = {
            online: 'Модель активна',
            loading: 'Модель запускается',
            offline: 'Модель остановлена',
            error: 'Ошибка runtime'
        };
        dot.className = `status-dot ${status}`;
        label.textContent = labels[status];
    },

    updateConnectionStatus(connected, label) {
        const status = connected ? 'online' : 'offline';
        const dot = document.getElementById('gateway-status-dot');
        dot.className = `status-dot ${status}`;
        document.getElementById('gateway-status-short').textContent = connected ? 'API доступен' : 'API недоступен';
        document.getElementById('gateway-status').textContent = label;
        document.getElementById('gateway-status').className = `mini-status ${connected ? 'online' : 'status-stopped'}`;
        document.getElementById('gateway-status-card').textContent = label;
        const detail = document.getElementById('gateway-status-detail');
        detail.classList.toggle('is-connected', connected);
        detail.querySelector('.status-dot').className = `status-dot ${status}`;
        detail.lastElementChild.textContent = label;
    },

    updateRuntimeControls(state) {
        const canStop = ['ready', 'starting', 'loading'].includes(state);
        document.getElementById('btn-stop-dashboard').disabled = !canStop;
    },

    updateChatControls(state, data) {
        const send = document.getElementById('chat-send');
        const stop = document.getElementById('chat-stop');
        const status = document.getElementById('chat-status');
        if (!send || !status) return;
        send.disabled = state !== 'ready' || this.chat.busy;
        if (stop) stop.hidden = !this.chat.busy;
        if (this.chat.busy) {
            status.textContent = window.FluxAiBotI18n.translate('Модель отвечает…');
            return;
        }
        if (state === 'ready') {
            const model = data.active_model?.display_name || 'FluxAiBot';
            const context = Number(data.runtime_effective_context_tokens || 0);
            const contextLabel = context > 0 ? ` · ${this.formatContextTokens(context)}` : '';
            status.textContent = window.FluxAiBotI18n.translate(
                'Модель: {{model}}{{context}}. Введите сообщение и нажмите Enter.'
            )
                .replace('{{model}}', model)
                .replace('{{context}}', contextLabel);
        } else if (state === 'starting' || state === 'loading') {
            status.textContent = window.FluxAiBotI18n.translate('Модель загружается…');
        } else if (state === 'failed') {
            status.textContent = window.FluxAiBotI18n.translate('Модель не запущена из-за ошибки. Проверьте сообщение об ошибке.');
        } else {
            status.textContent = window.FluxAiBotI18n.translate('Модель не запущена. Запустите её на вкладке «Модели».');
        }
    },

    async loadIntegrations() {
        const button = document.querySelector('[data-action="refresh-integrations"]');
        if (button) button.disabled = true;
        try {
            const integrations = await TauriAPI.invoke('discover_integrations');
            if (!Array.isArray(integrations)) {
                throw new Error('Приложение вернуло некорректный список интеграций.');
            }
            const found = integrations.filter(integration =>
                ['Detected', 'Configured', 'Verified'].includes(integration.status)
            ).length;
            document.getElementById('stat-integrations').textContent = String(found);
            this.renderIntegrations(integrations);
        } catch (error) {
            this.showMessage(`Не удалось проверить приложения: ${this.errorMessage(error)}`);
            document.getElementById('integrations-grid').replaceChildren(
                this.createEmptyState('Список приложений недоступен', this.errorMessage(error))
            );
        } finally {
            if (button) button.disabled = false;
        }
    },

    async loadLmStudioStatus() {
        const button = document.querySelector('[data-action="refresh-lmstudio"]');
        if (button) button.disabled = true;
        try {
            const status = await TauriAPI.invoke('get_lm_studio_status');
            if (!status || typeof status.detected !== 'boolean' || !Array.isArray(status.models)) {
                throw new Error('LM Studio вернул некорректный список моделей.');
            }
            this.lmStudio = status;
            this.renderLmStudio(status);
            await this.updateOpenCodeConfig();
            return status;
        } catch (error) {
            this.lmStudio = null;
            this.renderLmStudio(null);
            await this.updateOpenCodeConfig();
            this.showLmStudioMessage(`Не удалось получить состояние LM Studio: ${this.errorMessage(error)}`);
            return null;
        } finally {
            if (button) button.disabled = false;
        }
    },

    renderLmStudio(status) {
        const grid = document.getElementById('lmstudio-models');
        const state = document.getElementById('lmstudio-server-state');
        const loadedCount = status?.models?.filter(model => model.loaded).length || 0;
        document.getElementById('lmstudio-loaded-count').textContent = String(loadedCount);
        grid.replaceChildren();

        if (!status) {
            state.textContent = 'Состояние LM Studio недоступно. Проверьте lms CLI и нажмите «Обновить».';
            grid.append(this.createEmptyState('Список моделей недоступен', 'Приложение не смогло связаться с lms CLI.'));
            return;
        }
        if (!status.detected) {
            state.textContent = 'LM Studio не найден. Установите и запустите LM Studio, затем проверьте наличие lms CLI.';
            grid.append(this.createEmptyState('LM Studio не найден', 'Модели из локальной папки можно запускать во встроенном runtime на вкладке «Модели».'));
            return;
        }

        const version = status.version ? ` · ${status.version}` : ' · версия неизвестна';
        const server = status.server_running
            ? window.FluxAiBotI18n.translate(
                `Сервер LM Studio работает на 127.0.0.1:{{port}}{{version}}.`
                    .replace('{{port}}', status.server_port || 'порт не определён')
                    .replace('{{version}}', version)
            )
            : window.FluxAiBotI18n.translate(
                `Сервер LM Studio остановлен{{version}}. Нажмите «Загрузить» у модели, чтобы запустить его на localhost.`
                    .replace('{{version}}', version)
            );
        state.textContent = `${server} ${window.FluxAiBotI18n.translate(
            `Загружено моделей: {{count}}.`.replace('{{count}}', String(loadedCount))
        )}`;
        if (!status.models.length) {
            grid.append(this.createEmptyState('В библиотеке LM Studio нет моделей', 'Импортируйте GGUF в LM Studio, затем нажмите «Обновить».'));
        } else {
            status.models.forEach(model => {
                const card = document.createElement('article');
                card.className = `model-card${model.loaded ? ' is-active' : ''}`;

                const heading = document.createElement('div');
                heading.className = 'model-card-head';
                const symbol = document.createElement('span');
                symbol.className = 'model-symbol';
                symbol.textContent = 'LM';
                const title = document.createElement('div');
                title.className = 'model-title-wrap';
                const name = document.createElement('h3');
                name.className = 'model-name';
                name.textContent = model.displayName || model.modelKey;
                const size = document.createElement('span');
                size.className = 'model-size';
                size.textContent = this.formatBytes(model.sizeBytes);
                title.append(name, size);
                heading.append(symbol, title);
                if (model.loaded) {
                    const badge = document.createElement('span');
                    badge.className = 'model-badge';
                    badge.textContent = 'Загружена';
                    heading.append(badge);
                }

                const path = document.createElement('p');
                path.className = 'model-path';
                path.textContent = model.path || model.modelKey;
                path.title = path.textContent;
                const footer = document.createElement('div');
                footer.className = 'model-card-footer';
                const architecture = document.createElement('span');
                architecture.className = 'subtle-text';
                architecture.textContent = model.architecture || 'GGUF';
                const action = document.createElement('button');
                action.type = 'button';
                action.className = `btn btn-small ${model.loaded ? 'btn-secondary' : 'btn-primary'}`;
                const canUnload = model.loaded && status.server_running;
                action.dataset.action = canUnload ? 'unload-lmstudio-model' : 'load-lmstudio-model';
                action.dataset.modelKey = model.modelKey;
                action.textContent = this.lmStudioBusy
                    ? 'Подождите…'
                    : canUnload ? 'Выгрузить' : model.loaded ? 'Запустить сервер' : 'Загрузить';
                action.disabled = this.lmStudioBusy || (model.loaded && !model.modelId);
                footer.append(architecture, action);
                card.append(heading, path, footer);
                grid.append(card);
            });
        }
    },

    async updateOpenCodeConfig() {
        const buttons = document.querySelectorAll('[data-action="copy-opencode-config"]');
        const snippet = document.getElementById('opencode-config');
        const requestId = (this.openCodeConfigRequest || 0) + 1;
        this.openCodeConfigRequest = requestId;
        this.openCodeModels = null;
        buttons.forEach(button => { button.disabled = true; });
        if (snippet) snippet.textContent = window.FluxAiBotI18n.translate('Получаем список доступных моделей из FluxAiBot…');
        const summary = document.getElementById('opencode-model-summary');
        if (summary) {
            summary.textContent = window.FluxAiBotI18n.translate('Проверяем модели…');
            summary.className = 'mini-status';
        }
        try {
            const payload = await TauriAPI.invoke('get_gateway_models');
            const models = Array.isArray(payload.data)
                ? payload.data
                    .filter(model => typeof model.id === 'string' && model.id)
                    .map(model => {
                        const config = { name: model.name || model.id };
                        if (Number.isSafeInteger(model.context_length) && model.context_length > 0) {
                            config.limit = { context: model.context_length };
                        }
                        return [model.id, config];
                    })
                : [];
            if (requestId !== this.openCodeConfigRequest) return;
            if (!models.length) {
                const message = window.FluxAiBotI18n.translate('Модели пока не запущены. Запустите GGUF или загрузите модель в Ollama / LM Studio.');
                if (snippet) snippet.textContent = message;
                if (summary) {
                    summary.textContent = window.FluxAiBotI18n.translate('Нет запущенных моделей');
                    summary.className = 'mini-status status-stopped';
                }
                return;
            }
            this.openCodeModels = Object.fromEntries(models);
            if (snippet) snippet.textContent = JSON.stringify(this.buildOpenCodeConfig('<токен FluxAiBot>'), null, 2);
            buttons.forEach(button => { button.disabled = false; });
            if (summary) {
                summary.className = 'mini-status online';
                const counts = models.reduce((result, [id]) => {
                    const source = id.startsWith('ollama:')
                        ? 'Ollama'
                        : id.startsWith('lmstudio:')
                            ? 'LM Studio'
                            : 'FluxAiBot';
                    result[source] = (result[source] || 0) + 1;
                    return result;
                }, {});
                const providers = Object.entries(counts).map(([source, count]) => `${source}: ${count}`).join(' · ');
                summary.textContent = window.FluxAiBotI18n.translate(
                    `Доступно моделей: ${models.length} · ${providers}`
                );
            }
        } catch (error) {
            if (requestId !== this.openCodeConfigRequest) return;
            const message = window.FluxAiBotI18n.translate(
                `Не удалось обновить модели: ${this.errorMessage(error)}`
            );
            if (snippet) snippet.textContent = message;
            if (summary) {
                summary.textContent = window.FluxAiBotI18n.translate('Ошибка обновления');
                summary.className = 'mini-status status-stopped';
            }
            this.showMessage(message);
        }
    },

    buildOpenCodeConfig(token) {
        return {
            $schema: 'https://opencode.ai/config.json',
            providers: {
                fluxaibot: {
                    name: 'FluxAiBot (Ollama + LM Studio + local)',
                    package: '@opencode/ai/providers/openai-compatible',
                    settings: {
                        baseURL: 'http://127.0.0.1:12345/v1'
                    },
                    headers: {
                        Authorization: `Bearer ${token}`
                    },
                    models: this.openCodeModels || {}
                }
            },
            mcp: {
                servers: {
                    'fluxaibot-memory': {
                        type: 'remote',
                        url: 'http://127.0.0.1:12345/mcp',
                        oauth: false,
                        codemode: false,
                        headers: {
                            Authorization: `Bearer ${token}`
                        }
                    }
                }
            }
        };
    },

    async setRuntimeContextTokens(tokens) {
        const select = document.getElementById('runtime-context-select');
        const previous = String(this.status?.runtime_context_tokens || 8192);
        try {
            await TauriAPI.invoke('set_runtime_context_tokens', { tokens });
            if (this.status) this.status.runtime_context_tokens = tokens;
            const label = this.formatContextTokens(tokens);
            this.showMessage(`Размер контекста сохранён: ${label}. Запустите модель, чтобы применить настройку.`, 'success');
        } catch (error) {
            if (select) select.value = previous;
            this.showMessage(`Не удалось изменить размер контекста: ${this.errorMessage(error)}`);
        }
    },

    async setRuntimeKvCache(mode) {
        const select = document.getElementById('runtime-kv-select');
        const previous = String(this.status?.runtime_kv_cache || 'auto');
        try {
            await TauriAPI.invoke('set_runtime_kv_cache', { mode });
            if (this.status) this.status.runtime_kv_cache = mode;
            this.showMessage('Режим KV-кэша сохранён. Он применится при следующем запуске модели.', 'success');
        } catch (error) {
            if (select) select.value = previous;
            this.showMessage(`Не удалось изменить режим KV-кэша: ${this.errorMessage(error)}`);
        }
    },

    isDiffusionModel(model) {
        const architecture = String(model.architecture || '').toLowerCase();
        const name = String(model.display_name || model.path || '').toLowerCase();
        const families = [
            'ltxv', 'ltx', 'wan', 'hunyuan_video', 'hunyuanvideo', 'cogvideox',
            'mochi', 'animatediff', 'svd', 'stable_diffusion', 'sdxl', 'flux',
            'pixart', 'auraflow', 'kolors', 'lumina', 'hidream', 'cosmos'
        ];
        if (families.some(family =>
            architecture === family
            || architecture.startsWith(`${family}_`)
            || architecture.startsWith(`${family}-`)
        )) return true;
        return /(^|[-_/])ltx|wan2|hunyuan.*video|cogvideo|animatediff/.test(name);
    },

    formatContextTokens(tokens) {
        const value = Number(tokens);
        if (!Number.isFinite(value) || value <= 0) return '—';
        const labels = {
            8192: '8k',
            32768: '32k',
            65536: '64k',
            131072: '128k',
            200000: '200k',
            262144: '256k',
            1000000: '1M'
        };
        if (labels[value]) return labels[value];
        if (value >= 1000000) return `${Number((value / 1000000).toFixed(1))}M`;
        return `${Math.round(value / 1024)}k`;
    },

    async sendChatMessage() {
        if (this.chat.busy) return;
        const input = document.getElementById('chat-input');
        const text = input.value.trim();
        if (!text) return;
        if (this.status?.runtime_state !== 'ready') {
            this.showMessage('Сначала запустите модель на вкладке «Модели».');
            return;
        }
        const empty = document.getElementById('chat-empty');
        if (empty) empty.remove();
        input.value = '';
        this.chat.messages.push({ role: 'user', content: text });
        this.renderChatMessage('user', text);

        const assistant = this.renderChatMessage('assistant', '');
        this.chat.busy = true;
        this.chat.discard = false;
        this.chat.controller = new AbortController();
        this.updateChatControls('ready', this.status);

        let assistantText = '';
        let reasoningText = '';
        try {
            const token = await TauriAPI.invoke('get_api_token');
            const response = await fetch(`${this.status.api_url}/v1/chat/completions`, {
                method: 'POST',
                headers: {
                    'Content-Type': 'application/json',
                    Authorization: `Bearer ${token}`
                },
                body: JSON.stringify({
                    model: 'fluxaibot:active',
                    messages: this.chat.messages,
                    stream: true
                }),
                signal: this.chat.controller.signal
            });
            if (!response.ok) {
                const body = await response.text();
                let detail = body;
                try {
                    const payload = JSON.parse(body);
                    detail = payload.error?.message || body;
                } catch (_) { /* keep raw body */ }
                throw new Error(detail || `HTTP ${response.status}`);
            }
            if (!response.body) throw new Error('Браузер не поддерживает потоковый ответ.');
            const reader = response.body.getReader();
            const decoder = new TextDecoder();
            let buffer = '';
            while (true) {
                const { done, value } = await reader.read();
                if (done) break;
                buffer += decoder.decode(value, { stream: true });
                const lines = buffer.split('\n');
                buffer = lines.pop() ?? '';
                for (const rawLine of lines) {
                    const line = rawLine.trim();
                    if (!line.startsWith('data:')) continue;
                    const data = line.slice(5).trim();
                    if (!data || data === '[DONE]') continue;
                    let payload;
                    try {
                        payload = JSON.parse(data);
                    } catch (_) {
                        continue;
                    }
                    if (payload.error) {
                        throw new Error(payload.error.message || 'Ошибка модели.');
                    }
                    const delta = payload.choices?.[0]?.delta || {};
                    if (typeof delta.reasoning_content === 'string' && delta.reasoning_content) {
                        reasoningText += delta.reasoning_content;
                        assistant.setReasoning(reasoningText);
                    }
                    if (typeof delta.content === 'string' && delta.content) {
                        assistantText += delta.content;
                        assistant.setContent(assistantText);
                    }
                    this.scrollChatToBottom();
                }
            }
            if (this.chat.discard) {
                assistant.remove();
            } else if (assistantText.trim()) {
                this.chat.messages.push({ role: 'assistant', content: assistantText });
                this.addLog('Ответ модели получен в чате.');
            } else if (!reasoningText.trim()) {
                assistant.remove();
                this.showMessage('Модель вернула пустой ответ. Попробуйте другой запрос или модель.');
            }
            if (assistantText.trim() || reasoningText.trim()) {
                this.showMessage('', 'success');
            }
        } catch (error) {
            if (error?.name === 'AbortError') {
                if (this.chat.discard) {
                    assistant.remove();
                } else if (assistantText.trim()) {
                    this.chat.messages.push({ role: 'assistant', content: assistantText });
                } else {
                    assistant.remove();
                }
                this.showMessage('Генерация остановлена.', 'info');
            } else {
                assistant.remove();
                this.showMessage(`Ошибка чата: ${this.errorMessage(error)}`);
            }
        } finally {
            this.chat.busy = false;
            this.chat.controller = null;
            this.chat.discard = false;
            this.updateChatControls(this.status?.runtime_state || 'stopped', this.status || {});
            document.getElementById('chat-input')?.focus();
        }
    },

    stopChatMessage() {
        this.chat.controller?.abort();
    },

    clearChat() {
        this.chat.discard = Boolean(this.chat.controller);
        this.chat.controller?.abort();
        this.chat.messages = [];
        const container = document.getElementById('chat-messages');
        if (!container) return;
        const empty = document.createElement('div');
        empty.className = 'chat-empty';
        empty.id = 'chat-empty';
        const title = document.createElement('strong');
        title.textContent = 'Начните диалог';
        const description = document.createElement('p');
        description.textContent = 'Запустите модель и напишите сообщение. История хранится только в памяти этого окна.';
        empty.append(title, description);
        container.replaceChildren(empty);
        this.updateChatControls(this.status?.runtime_state || 'stopped', this.status || {});
    },

    async loadMediaStatus() {
        try {
            const status = await TauriAPI.invoke('get_media_status');
            this.mediaStatus = status;
            this.updateMediaStatus(status);
        } catch (_) {
            this.updateMediaStatus({ running: false });
        }
    },

    updateMediaStatus(status) {
        const label = document.getElementById('media-status');
        const stop = document.getElementById('media-stop');
        if (!label) return;
        const running = Boolean(status?.running);
        if (stop) stop.hidden = !running;
        if (running) {
            label.textContent = `Studio запущен: ${status.url || 'http://127.0.0.1:12347'}`;
        } else if (status?.error) {
            label.textContent = `Ошибка: ${status.error}`;
        } else {
            label.textContent = 'Не запущено';
        }
    },

    async openMediaStudio() {
        const buttons = document.querySelectorAll('[data-action="open-media-studio"]');
        buttons.forEach(button => { button.disabled = true; });
        this.showMessage('Запускаем Diffusion Studio…', 'info');
        try {
            const url = await TauriAPI.invoke('open_media_studio', {
                locale: window.FluxAiBotI18n.getLocale()
            });
            await this.loadMediaStatus();
            this.showMessage('Video Studio открыт. Выберите модель, text encoder и VAE в окне Studio.', 'success');
            this.addLog(`Diffusion Studio запущен: ${url}`);
        } catch (error) {
            this.showMessage(`Не удалось запустить Video Studio: ${this.errorMessage(error)}`);
        } finally {
            buttons.forEach(button => { button.disabled = false; });
        }
    },

    async stopMediaStudio() {
        try {
            await TauriAPI.invoke('stop_media_studio');
            await this.loadMediaStatus();
            this.showMessage('Diffusion Studio остановлен.', 'info');
        } catch (error) {
            this.showMessage(`Не удалось остановить Video Studio: ${this.errorMessage(error)}`);
        }
    },

    renderChatMessage(role, text) {
        const container = document.getElementById('chat-messages');
        const row = document.createElement('div');
        row.className = `chat-message ${role}`;
        const bubble = document.createElement('div');
        bubble.className = 'chat-bubble';
        const content = document.createElement('div');
        content.className = 'chat-content';
        content.textContent = text;
        bubble.append(content);
        row.append(bubble);
        container.append(row);
        this.scrollChatToBottom();
        return {
            row,
            content,
            reasoning: null,
            setContent(value) {
                content.textContent = value;
            },
            setReasoning(value) {
                if (!this.reasoning) {
                    this.reasoning = document.createElement('div');
                    this.reasoning.className = 'chat-reasoning';
                    bubble.append(this.reasoning);
                }
                this.reasoning.textContent = value;
            },
            remove() {
                row.remove();
            }
        };
    },

    scrollChatToBottom() {
        const container = document.getElementById('chat-messages');
        if (container) container.scrollTop = container.scrollHeight;
    },

    async loadLmStudioModel(modelKey) {
        if (!modelKey || this.lmStudioBusy) return;
        this.lmStudioBusy = true;
        this.renderLmStudio(this.lmStudio);
        this.showLmStudioMessage('Оцениваем ресурсы и загружаем модель. Это может занять несколько минут.', 'info');
        try {
            const result = await TauriAPI.invoke('load_lm_studio_model', { modelKey });
            const refreshed = await this.loadLmStudioStatus();
            if (!refreshed) return;
            const estimate = result?.estimate ? ` Оценка LM Studio: ${result.estimate}` : '';
            this.showLmStudioMessage(`Модель загружена в LM Studio.${estimate}`, 'success');
            this.addLog(`Модель ${result?.model?.displayName || modelKey} загружена в LM Studio.`);
        } catch (error) {
            this.showLmStudioMessage(`Не удалось загрузить модель: ${this.errorMessage(error)}`);
        } finally {
            this.lmStudioBusy = false;
            if (this.lmStudio) this.renderLmStudio(this.lmStudio);
        }
    },

    async unloadLmStudioModel(modelKey) {
        if (!modelKey || this.lmStudioBusy) return;
        this.lmStudioBusy = true;
        this.renderLmStudio(this.lmStudio);
        try {
            await TauriAPI.invoke('unload_lm_studio_model', { modelKey });
            const refreshed = await this.loadLmStudioStatus();
            if (!refreshed) return;
            this.showLmStudioMessage('Модель выгружена из LM Studio.', 'success');
            this.addLog(`Модель ${modelKey} выгружена из LM Studio.`);
        } catch (error) {
            this.showLmStudioMessage(`Не удалось выгрузить модель: ${this.errorMessage(error)}`);
        } finally {
            this.lmStudioBusy = false;
            if (this.lmStudio) this.renderLmStudio(this.lmStudio);
        }
    },

    showLmStudioMessage(message, type = 'error') {
        const element = document.getElementById('lmstudio-message');
        element.textContent = message
            ? window.FluxAiBotI18n.translate(message)
            : '';
        element.className = message ? `app-message ${type}` : 'app-message';
        element.hidden = !message;
    },

    async copyOpenCodeConfig() {
        try {
            await this.updateOpenCodeConfig();
            if (!this.openCodeModels || !Object.keys(this.openCodeModels).length) {
                throw new Error('Сначала запустите хотя бы один локальный runtime и обновите каталог моделей.');
            }
            const token = await TauriAPI.invoke('get_api_token');
            const text = JSON.stringify(this.buildOpenCodeConfig(token), null, 2);
            await navigator.clipboard.writeText(text);
            this.showLmStudioMessage('Конфигурация OpenCode с токеном FluxAiBot скопирована. Не передавайте её другим людям.', 'success');
        } catch (error) {
            this.showLmStudioMessage(`Не удалось скопировать конфигурацию: ${this.errorMessage(error)}`);
        }
    },

    renderIntegrations(integrations) {
        const grid = document.getElementById('integrations-grid');
        grid.replaceChildren();
        if (!integrations.length) {
            grid.append(this.createEmptyState('Приложения не найдены', 'Список интеграций пуст.'));
            return;
        }

        integrations.forEach(integration => {
            const card = document.createElement('article');
            card.className = 'integration-card';

            const header = document.createElement('div');
            header.className = 'integration-header';
            const name = document.createElement('h2');
            name.className = 'integration-name';
            name.textContent = integration.app || 'Неизвестное приложение';

            const rawStatus = String(integration.status || 'Unknown');
            const statusClass = rawStatus
                .replace(/([a-z])([A-Z])/g, '$1-$2')
                .replace(/_/g, '-')
                .toLowerCase();
            const status = document.createElement('span');
            status.className = `integration-status status-${statusClass}`;
            status.textContent = this.integrationStatusLabel(rawStatus);
            header.append(name, status);
            card.append(header);

            if (integration.detected_version) {
                const version = document.createElement('p');
                version.className = 'integration-version';
                version.textContent = window.FluxAiBotI18n.translate(
                    `Обнаружена версия {{version}}`.replace('{{version}}', integration.detected_version)
                );
                card.append(version);
            }
            if (integration.notes) {
                const notes = document.createElement('p');
                notes.className = 'integration-notes';
                notes.textContent = window.FluxAiBotI18n.translate(integration.notes);
                card.append(notes);
            }

            const features = document.createElement('div');
            features.className = 'integration-features';
            (integration.features || []).forEach(feature => {
                const row = document.createElement('div');
                row.className = 'feature-item';
                const mark = document.createElement('span');
                mark.className = `feature-mark${feature.supported ? ' is-supported' : ''}`;
                mark.textContent = feature.supported ? '✓' : '—';
                const text = document.createElement('span');
                const featureName = window.FluxAiBotI18n.translate(feature.name);
                const featureNote = feature.note
                    ? window.FluxAiBotI18n.translate(feature.note)
                    : '';
                text.textContent = featureNote
                    ? `${featureName}: ${featureNote}`
                    : featureName;
                row.append(mark, text);
                features.append(row);
            });
            card.append(features);
            grid.append(card);
        });
    },

    integrationStatusLabel(status) {
        const labels = {
            NotDetected: 'Не найдено',
            Detected: 'Найдено',
            Configurable: 'Требует настройки',
            Applying: 'Настройка',
            Configured: 'Настроено',
            Verified: 'Проверено',
            Failed: 'Ошибка проверки',
            ManualActionRequired: 'Нужно действие',
            Unsupported: 'Не поддерживается'
        };
        return labels[status] || 'Статус неизвестен';
    },

    startHeartbeat() {
        if (this.heartbeat) window.clearInterval(this.heartbeat);
        this.heartbeat = window.setInterval(() => {
            if (document.visibilityState === 'visible') this.loadStatus();
        }, 5000);
    },

    addLog(message) {
        const log = document.getElementById('activity-log');
        const empty = log.querySelector('.log-empty');
        if (empty) empty.remove();

        const entry = document.createElement('div');
        entry.className = 'log-entry';
        const time = document.createElement('time');
        time.className = 'log-time';
        time.dateTime = new Date().toISOString();
        time.textContent = new Date().toLocaleTimeString();
        const text = document.createElement('span');
        text.className = 'log-msg';
        text.textContent = window.FluxAiBotI18n.translate(message);
        entry.append(time, text);
        log.append(entry);

        while (log.children.length > 60) log.firstElementChild.remove();
        log.scrollTop = log.scrollHeight;
    },

    clearLog() {
        const log = document.getElementById('activity-log');
        log.replaceChildren();
        const empty = document.createElement('div');
        empty.className = 'log-empty';
        empty.textContent = 'Журнал очищен. Новые события появятся здесь.';
        log.append(empty);
    },

    async selectModelsFolder() {
        try {
            const folder = await TauriAPI.invoke('open_folder_dialog');
            if (!folder) return;
            this.modelsFolder = folder;
            document.getElementById('folder-path').textContent = folder;
            this.showMessage('');
            await this.scanModels();
        } catch (error) {
            this.showMessage(`Не удалось выбрать папку: ${this.errorMessage(error)}`);
        }
    },

    async scanModels() {
        if (!this.modelsFolder) {
            this.showMessage('Сначала выберите папку с моделями.');
            return;
        }
        const button = document.getElementById('btn-scan');
        button.disabled = true;
        button.innerHTML = '<span aria-hidden="true">↻</span> Сканирование…';
        this.showMessage('');
        try {
            const result = await TauriAPI.invoke('scan_models', { folders: [this.modelsFolder] });
            if (!Array.isArray(result?.models)) {
                throw new Error('Приложение вернуло некорректный список моделей.');
            }
            this.models = result.models;
            this.renderModels(this.models);
            document.getElementById('stat-models').textContent = String(this.models.length);
            document.getElementById('nav-model-count').textContent = String(this.models.length);
            this.addLog(`Сканирование завершено: найдено GGUF-моделей — ${this.models.length}.`);
            this.showMessage(`Сканирование завершено. Найдено моделей: ${this.models.length}.`, 'success');
        } catch (error) {
            this.showMessage(`Ошибка сканирования моделей: ${this.errorMessage(error)}`);
        } finally {
            button.disabled = false;
            button.innerHTML = '<span aria-hidden="true">↻</span> Сканировать';
        }
    },

    async downloadRecommendedModel(button) {
        if (this.hubDownloadButton || this.hubDownloadPoll) {
            this.showMessage('Дождитесь завершения текущей загрузки модели.');
            return;
        }
        const originalText = button.textContent;
        const repoId = button.dataset.repoId;
        const quantization = button.dataset.variant;
        const maxSizeGb = Number(button.dataset.maxSize);
        button.disabled = true;
        button.textContent = 'Проверяем модель…';
        this.hubDownloadButton = button;
        this.hubDownloadButtonText = originalText;

        const search = document.getElementById('hub-search');
        const maxSize = document.getElementById('hub-size-filter');
        const purpose = document.getElementById('hub-purpose-filter');
        const recommendedOnly = document.getElementById('hub-recommended-only');
        search.value = repoId;
        maxSize.value = String(maxSizeGb);
        purpose.value = 'all';
        recommendedOnly.checked = false;

        try {
            const result = await TauriAPI.invoke('search_huggingface_models', {
                query: repoId,
                maxSizeGb
            });
            if (!Array.isArray(result?.models)) {
                throw new Error('Hugging Face вернул некорректный список моделей.');
            }
            const model = result.models.find(item => item.repo_id === repoId);
            if (!model) {
                throw new Error(`Официальный репозиторий ${repoId} не найден или недоступен.`);
            }
            const variant = model.variants.find(item =>
                item.label.toUpperCase().includes(quantization)
            );
            if (!variant) {
                throw new Error(`В репозитории ${repoId} не найден вариант ${quantization}.`);
            }

            this.hubModels = [model];
            this.hubPreferredVariant = null;
            this.renderHubModels();
            await this.startHubDownload(model, variant, button, originalText);
        } catch (error) {
            button.disabled = false;
            button.textContent = originalText;
            if (this.hubDownloadButton === button) {
                this.hubDownloadButton = null;
                this.hubDownloadButtonText = null;
            }
            this.showMessage(`Не удалось скачать рекомендованную модель: ${this.errorMessage(error)}`);
        }
    },

    async searchHubModels(preferredVariant = null) {
        this.hubPreferredVariant = preferredVariant;
        const button = document.getElementById('hub-search-button');
        const query = document.getElementById('hub-search').value.trim();
        const maxSize = document.getElementById('hub-size-filter').value;
        button.disabled = true;
        button.textContent = 'Ищем…';
        document.getElementById('hub-results-count').textContent = 'Запрос к Hugging Face…';
        try {
            const result = await TauriAPI.invoke('search_huggingface_models', {
                query,
                maxSizeGb: maxSize ? Number(maxSize) : null
            });
            if (!Array.isArray(result?.models)) {
                throw new Error('Hugging Face вернул некорректный список моделей.');
            }
            this.hubModels = preferredVariant
                ? result.models.filter(model => model.repo_id === preferredVariant.repoId)
                : result.models;
            const devices = Array.isArray(result.compute_devices) ? result.compute_devices : [];
            const gpuInfo = result.available_vram_bytes
                ? ` · ${window.FluxAiBotI18n.translate(
                    `VRAM: {{memory}} свободно`.replace('{{memory}}', this.formatBytes(result.available_vram_bytes))
                )}`
                : '';
            const deviceInfo = devices.length ? ` · ${devices.map(device => device.name).join(', ')}` : '';
            document.getElementById('hub-hardware-info').textContent =
                window.FluxAiBotI18n.translate(
                    `ОЗУ: {{total}} всего, {{available}} доступно сейчас{{gpu}}{{devices}}`
                        .replace('{{total}}', this.formatBytes(result.total_memory_bytes))
                        .replace('{{available}}', this.formatBytes(result.available_memory_bytes))
                        .replace('{{gpu}}', gpuInfo)
                        .replace('{{devices}}', deviceInfo)
                );
            this.renderHubModels();
            const warnings = [];
            if (result.warnings?.length) {
                warnings.push(window.FluxAiBotI18n.translate(
                    `Часть результатов Hugging Face пропущена. Например: ${result.warnings[0]}`
                ));
            }
            if (result.hardware_warnings?.length) {
                warnings.push(window.FluxAiBotI18n.translate(
                    `Проверка GPU: ${result.hardware_warnings[0]}`
                ));
            }
            if (warnings.length) {
                this.showMessage(warnings.join(' '));
            }
        } catch (error) {
            document.getElementById('hub-results-count').textContent = 'Не удалось получить каталог';
            document.getElementById('hub-models-list').replaceChildren(
                this.createEmptyState('Поиск не выполнен', this.errorMessage(error))
            );
            this.showMessage(`Ошибка поиска на Hugging Face: ${this.errorMessage(error)}`);
        } finally {
            button.disabled = false;
            button.textContent = 'Найти модели';
        }
    },

    renderHubModels() {
        const grid = document.getElementById('hub-models-list');
        const recommendedOnly = document.getElementById('hub-recommended-only').checked;
        const purpose = document.getElementById('hub-purpose-filter').value;
        const seenRepositories = new Set();
        const models = this.hubModels.filter(model => {
            const key = String(model.repo_id || '').toLowerCase();
            if (!key || seenRepositories.has(key)) return false;
            seenRepositories.add(key);
            return (!recommendedOnly || model.recommended_for_memory)
                && (purpose === 'all' || model.purpose === purpose);
        });
        const locale = window.FluxAiBotI18n.getLocale();
        const count = Number(models.length).toLocaleString(locale);
        const resultCountTemplate = purpose === 'coding'
            ? recommendedOnly
                ? '{{count}} моделей для кодинга подходят по текущей доступной памяти'
                : '{{count}} моделей для кодинга'
            : purpose === 'universal'
                ? recommendedOnly
                    ? '{{count}} моделей универсальных подходят по текущей доступной памяти'
                    : '{{count}} моделей универсальных'
                : recommendedOnly
                    ? '{{count}} моделей подходят по текущей доступной памяти'
                    : '{{count}} моделей';
        document.getElementById('hub-results-count').textContent =
            window.FluxAiBotI18n.translate(resultCountTemplate.replace('{{count}}', count));
        grid.replaceChildren();
        if (!models.length) {
            grid.append(this.createEmptyState(
                this.hubModels.length ? 'Нет моделей под выбранный фильтр' : 'Модели не найдены',
                this.hubModels.length
                    ? 'Снимите фильтр по задаче или памяти, либо увеличьте максимальный размер.'
                    : 'Измените запрос и попробуйте снова.'
            ));
            return;
        }

        models.forEach(model => {
            const card = document.createElement('article');
            card.className = 'model-card hub-model-card';

            const head = document.createElement('div');
            head.className = 'model-card-head';
            const symbol = document.createElement('span');
            symbol.className = 'model-symbol';
            symbol.textContent = 'HF';
            const title = document.createElement('div');
            title.className = 'model-title-wrap';
            const name = document.createElement('h3');
            name.className = 'model-name';
            name.textContent = model.repo_id;
            const meta = document.createElement('span');
            meta.className = 'model-size';
            const locale = window.FluxAiBotI18n.getLocale();
            meta.textContent = `↓ ${Number(model.downloads || 0).toLocaleString(locale)} · ♥ ${Number(model.likes || 0).toLocaleString(locale)}`;
            title.append(name, meta);
            head.append(symbol, title);
            const repoLink = document.createElement('a');
            repoLink.className = 'hub-repo-link';
            repoLink.href = `https://huggingface.co/${model.repo_id.split('/').map(encodeURIComponent).join('/')}`;
            repoLink.target = '_blank';
            repoLink.rel = 'noopener noreferrer';
            repoLink.textContent = 'Карточка ↗';
            head.append(repoLink);

            const status = document.createElement('span');
            status.className = `model-badge${model.recommended_for_memory ? '' : ' model-badge-warning'}`;
            status.textContent = model.recommended_for_memory ? 'Есть вариант по ОЗУ/VRAM*' : 'Может не поместиться';
            const purposeBadge = document.createElement('span');
            purposeBadge.className = 'model-badge';
            purposeBadge.textContent = model.purpose === 'coding' ? 'Для кодинга*' : 'Универсальная';
            const badges = document.createElement('div');
            badges.className = 'hub-model-badges';
            badges.append(status, purposeBadge);

            const description = document.createElement('p');
            description.className = 'hub-model-description';
            description.textContent = window.FluxAiBotI18n.translate(
                'Лицензия: {{license}} · ориентир памяти от {{memory}} с учётом доступных ОЗУ и VRAM. Это оценка; сверяйте требования на странице автора.'
                    .replace('{{license}}', model.license || window.FluxAiBotI18n.translate('не указана в карточке'))
                    .replace('{{memory}}', this.formatBytes(model.estimated_ram_bytes))
            );

            const controls = document.createElement('div');
            controls.className = 'hub-model-controls';
            const variant = document.createElement('select');
            variant.className = 'select-control';
            variant.setAttribute('aria-label', `Вариант GGUF для ${model.repo_id}`);
            model.variants.forEach((item, index) => {
                const option = document.createElement('option');
                option.value = String(index);
                const recommended = item.recommended_for_memory
                    ? ` · ${window.FluxAiBotI18n.translate('подходит')}`
                    : '';
                const shards = item.files.length > 1
                    ? ` · ${window.FluxAiBotI18n.translate(
                        `{{count}} частей`.replace('{{count}}', Number(item.files.length).toLocaleString(locale))
                    )}`
                    : '';
                option.textContent = window.FluxAiBotI18n.translate(
                    '{{label}} · {{size}} · ОЗУ ~{{memory}}{{recommended}}{{shards}}'
                        .replace('{{label}}', item.label)
                        .replace('{{size}}', this.formatBytes(item.size_bytes))
                        .replace('{{memory}}', this.formatBytes(item.estimated_ram_bytes))
                        .replace('{{recommended}}', recommended)
                        .replace('{{shards}}', shards)
                );
                variant.append(option);
            });
            if (this.hubPreferredVariant?.repoId === model.repo_id) {
                const preferredIndex = model.variants.findIndex(item =>
                    item.label.toUpperCase().includes(this.hubPreferredVariant.quantization)
                );
                if (preferredIndex >= 0) variant.value = String(preferredIndex);
            }
            const download = document.createElement('button');
            download.type = 'button';
            download.className = 'btn btn-primary btn-small';
            download.dataset.action = 'download-hub-model';
            download.dataset.repoId = model.repo_id;
            download.dataset.revision = model.revision;
            download.dataset.modelIndex = String(this.hubModels.indexOf(model));
            download.textContent = 'Скачать';
            controls.append(variant, download);

            card.append(head, badges, description, controls);
            grid.append(card);
        });
    },

    async downloadHubModel(button) {
        const modelIndex = Number(button.dataset.modelIndex);
        const model = this.hubModels[modelIndex];
        const select = button.parentElement.querySelector('select');
        const selected = model?.variants[Number(select?.value || 0)];
        if (!model || !selected) {
            this.showMessage('Не удалось определить вариант модели для скачивания.');
            return;
        }
        await this.startHubDownload(model, selected, button, button.textContent);
    },

    async startHubDownload(model, selected, button, originalText) {
        if (this.hubDownloadButton && this.hubDownloadButton !== button) {
            button.disabled = false;
            button.textContent = originalText;
            this.showMessage('Дождитесь завершения текущей загрузки модели.');
            return;
        }
        button.disabled = true;
        button.textContent = 'Подготовка…';
        this.hubDownloadButton = button;
        this.hubDownloadButtonText = originalText;
        this.showHubDownloadProgress({
            state: 'preparing',
            repo_id: model.repo_id,
            downloaded_bytes: 0,
            total_bytes: selected.size_bytes
        });
        try {
            await TauriAPI.invoke('start_huggingface_download', {
                repoId: model.repo_id,
                revision: model.revision,
                files: selected.files
            });
            this.pollHubDownload();
        } catch (error) {
            button.disabled = false;
            button.textContent = originalText;
            this.hubDownloadButton = null;
            this.hubDownloadButtonText = null;
            document.getElementById('hub-download-progress').hidden = true;
            this.showMessage(`Не удалось начать загрузку: ${this.errorMessage(error)}`);
        }
    },

    pollHubDownload() {
        if (this.hubDownloadPoll) window.clearInterval(this.hubDownloadPoll);
        const update = async () => {
            try {
                const progress = await TauriAPI.invoke('get_huggingface_download_progress');
                this.showHubDownloadProgress(progress);
                if (['completed', 'cancelled', 'failed'].includes(progress.state)) {
                    window.clearInterval(this.hubDownloadPoll);
                    this.hubDownloadPoll = null;
                    document.querySelectorAll('[data-action="download-hub-model"]').forEach(button => {
                        button.disabled = false;
                        button.textContent = 'Скачать';
                    });
                    if (this.hubDownloadButton) {
                        this.hubDownloadButton.disabled = false;
                        this.hubDownloadButton.textContent = this.hubDownloadButtonText || 'Скачать';
                        this.hubDownloadButton = null;
                        this.hubDownloadButtonText = null;
                    }
                    if (progress.state === 'completed') {
                        this.showMessage('Модель загружена и добавлена в библиотеку.', 'success');
                        await this.loadStatus();
                        if (this.modelsFolder) await this.scanModels();
                    } else if (progress.state === 'failed') {
                        this.showMessage(`Ошибка загрузки модели: ${progress.error || 'неизвестная ошибка'}`);
                    } else {
                        this.showMessage('Загрузка модели отменена.', 'success');
                    }
                }
            } catch (error) {
                window.clearInterval(this.hubDownloadPoll);
                this.hubDownloadPoll = null;
                if (this.hubDownloadButton) {
                    this.hubDownloadButton.disabled = false;
                    this.hubDownloadButton.textContent = this.hubDownloadButtonText || 'Скачать';
                    this.hubDownloadButton = null;
                    this.hubDownloadButtonText = null;
                }
                this.showMessage(`Не удалось получить состояние загрузки: ${this.errorMessage(error)}`);
            }
        };
        update();
        this.hubDownloadPoll = window.setInterval(update, 800);
    },

    showHubDownloadProgress(progress) {
        const panel = document.getElementById('hub-download-progress');
        panel.hidden = false;
        const stateLabels = {
            preparing: 'Подготовка загрузки…',
            downloading: `Загрузка ${progress.file_name || ''}`.trim(),
            verifying: 'Проверка и сохранение модели…',
            completed: 'Загрузка завершена',
            cancelled: 'Загрузка отменена',
            failed: 'Ошибка загрузки'
        };
        const downloaded = Number(progress.downloaded_bytes || 0);
        const total = Number(progress.total_bytes || 0);
        const percentage = total > 0 ? Math.min(100, Math.floor(downloaded / total * 100)) : 0;
        document.getElementById('hub-progress-title').textContent =
            stateLabels[progress.state] || 'Подготовка загрузки…';
        document.getElementById('hub-progress-value').textContent =
            `${percentage}%`;
        document.getElementById('hub-progress-bar').value = percentage;
        document.getElementById('hub-progress-details').textContent =
            `${this.formatBytes(downloaded)} из ${this.formatBytes(total)} · ${progress.repo_id || ''}`;
        document.getElementById('hub-cancel-download').hidden =
            ['completed', 'cancelled', 'failed', 'idle'].includes(progress.state);
    },

    async cancelHubDownload() {
        const button = document.getElementById('hub-cancel-download');
        button.disabled = true;
        try {
            await TauriAPI.invoke('cancel_huggingface_download');
        } catch (error) {
            button.disabled = false;
            this.showMessage(`Не удалось отменить загрузку: ${this.errorMessage(error)}`);
        }
    },

    renderModels(modelList) {
        const grid = document.getElementById('models-list');
        const locale = window.FluxAiBotI18n.getLocale();
        const query = document.getElementById('model-search').value.trim().toLocaleLowerCase(locale);
        const filtered = modelList.filter(model =>
            String(model.display_name || '').toLocaleLowerCase(locale).includes(query)
        );
        document.getElementById('model-count').textContent =
            query ? `${filtered.length} из ${modelList.length}` : String(modelList.length);
        grid.replaceChildren();

        if (!modelList.length) {
            grid.append(this.createEmptyState(
                'Моделей пока нет',
                'Выберите папку с файлами .gguf и нажмите «Сканировать».',
                'select-folder',
                'Выбрать папку'
            ));
            return;
        }
        if (!filtered.length) {
            grid.append(this.createEmptyState('Ничего не найдено', 'Измените поисковый запрос.'));
            return;
        }

        filtered.forEach(model => {
            const active = this.status?.active_model?.id === model.id;
            const projector = model.role === 'projector' || /mmproj/i.test(
                `${model.display_name || ''} ${model.path || ''}`
            );
            const diffusion = this.isDiffusionModel(model);
            const shardTotal = Number(model.shard_total || 0);
            const shardIndex = Number(model.shard_index || 0);
            const shardMissing = Number(model.shard_missing || 0);
            const incompleteShard = shardTotal > 1 && shardMissing > 0;
            const nonFirstShard = shardTotal > 1 && shardIndex > 1;
            const blocked = projector || incompleteShard || nonFirstShard;
            const card = document.createElement('article');
            card.className = `model-card${active ? ' is-active' : ''}${projector ? ' is-projector' : ''}${diffusion ? ' is-diffusion' : ''}`;

            const head = document.createElement('div');
            head.className = 'model-card-head';
            const symbol = document.createElement('span');
            symbol.className = 'model-symbol';
            symbol.textContent = 'AI';
            const title = document.createElement('div');
            title.className = 'model-title-wrap';
            const name = document.createElement('h3');
            name.className = 'model-name';
            name.textContent = model.display_name || 'Модель без названия';
            const size = document.createElement('span');
            size.className = 'model-size';
            size.textContent = this.formatBytes(model.size);
            title.append(name, size);
            head.append(symbol, title);
            if (projector) {
                const badge = document.createElement('span');
                badge.className = 'model-badge model-badge-projector';
                badge.textContent = 'Проектор';
                head.append(badge);
            } else if (diffusion) {
                const badge = document.createElement('span');
                badge.className = 'model-badge';
                badge.textContent = 'Видео / изображения';
                head.append(badge);
            } else if (incompleteShard) {
                const badge = document.createElement('span');
                badge.className = 'model-badge model-badge-warning';
                badge.textContent = 'Набор неполный';
                head.append(badge);
            } else if (nonFirstShard) {
                const badge = document.createElement('span');
                badge.className = 'model-badge model-badge-warning';
                badge.textContent = `Часть ${shardIndex} из ${shardTotal}`;
                head.append(badge);
            } else if (active) {
                const badge = document.createElement('span');
                badge.className = 'model-badge';
                badge.textContent = 'Активна';
                head.append(badge);
            }

            const path = document.createElement('p');
            path.className = 'model-path';
            path.title = model.path || '';
            path.textContent = model.path || 'Путь к файлу недоступен';
            const note = document.createElement('p');
            note.className = 'model-note';
            note.textContent = projector
                ? 'Файл mmproj дополняет мультимодальную модель и не запускается отдельно. Выберите основной GGUF-файл.'
                : diffusion
                    ? 'Это diffusion-модель для видео/изображений. Откройте «Видео и фото» → «Открыть Video Studio», выберите рецепт и сгенерируйте видео или изображение.'
                    : incompleteShard
                        ? `Набор GGUF неполный: не хватает ${shardMissing} частей. Скачайте все части в одну папку.`
                        : nonFirstShard
                            ? `Это часть ${shardIndex} из ${shardTotal}. Запустите первую часть набора — llama.cpp сам найдёт остальные.`
                            : '';
            const footer = document.createElement('div');
            footer.className = 'model-card-footer';
            const format = document.createElement('span');
            format.className = 'subtle-text';
            const meta = ['GGUF'];
            if (Number(model.context_length) > 0) {
                meta.push(`${this.formatContextTokens(model.context_length)} ctx`);
            }
            if (model.architecture) meta.push(String(model.architecture));
            format.textContent = meta.join(' · ');
            const start = document.createElement('button');
            start.type = 'button';
            const runtimeState = this.status?.runtime_state;
            const switching = runtimeState === 'ready' && !active;
            start.className = `btn btn-small ${active ? 'btn-secondary' : 'btn-primary'}`;
            start.dataset.action = diffusion
                ? 'open-media-studio'
                : active
                    ? 'stop-runtime'
                    : switching
                        ? 'switch-model'
                        : 'start-model';
            start.dataset.modelId = model.id;
            start.textContent = projector
                ? 'Не запускается отдельно'
                : diffusion
                    ? 'Открыть Studio'
                    : incompleteShard
                        ? 'Нет частей набора'
                        : nonFirstShard
                            ? 'Выберите 1-ю часть'
                            : active
                                ? 'Остановить'
                                : switching
                                    ? 'Переключить на эту'
                                    : ['starting', 'loading', 'stopping'].includes(runtimeState)
                                        ? 'Подождите…'
                                        : 'Запустить';
            start.disabled = blocked || ['starting', 'loading', 'stopping'].includes(runtimeState);
            footer.append(format, start);
            card.append(head, path);
            if (projector || diffusion || incompleteShard || nonFirstShard) card.append(note);
            card.append(footer);
            grid.append(card);
        });
    },

    createEmptyState(title, description, action, actionLabel) {
        const state = document.createElement('div');
        state.className = 'empty-state';
        const icon = document.createElement('span');
        icon.className = 'empty-icon';
        icon.textContent = '◌';
        const heading = document.createElement('h3');
        heading.textContent = title;
        const text = document.createElement('p');
        text.textContent = description;
        state.append(icon, heading, text);
        if (action && actionLabel) {
            const button = document.createElement('button');
            button.type = 'button';
            button.className = 'btn btn-secondary';
            button.dataset.action = action;
            button.textContent = actionLabel;
            state.append(button);
        }
        return state;
    },

    async startModel(modelId, button) {
        if (!modelId) {
            this.showMessage('Не удалось определить выбранную модель. Просканируйте папку ещё раз.');
            return;
        }
        const model = this.models.find(item => item.id === modelId);
        if (!model) {
            this.showMessage('Модель больше не найдена в текущем списке. Просканируйте папку ещё раз.');
            return;
        }
        if (model.role === 'projector' || /mmproj/i.test(`${model.display_name || ''} ${model.path || ''}`)) {
            this.showMessage('Это файл визуального проектора mmproj, его нельзя запустить отдельно. Выберите основной GGUF-файл модели.');
            return;
        }
        if (this.isDiffusionModel(model)) {
            await this.openMediaStudio();
            return;
        }
        if (Number(model.shard_total) > 1 && Number(model.shard_index) > 1) {
            this.showMessage(`Это часть ${model.shard_index} из ${model.shard_total}. Запустите первую часть набора.`);
            return;
        }
        if (Number(model.shard_total) > 1 && Number(model.shard_missing) > 0) {
            this.showMessage(`Набор GGUF неполный: не хватает ${model.shard_missing} частей. Скачайте все части в одну папку.`);
            return;
        }
        if (button) {
            button.disabled = true;
            button.textContent = 'Запуск…';
        }
        this.showMessage('');
        try {
            const result = await TauriAPI.invoke('start_runtime', { modelId });
            this.addLog(result.already_running
                ? `Модель уже активна: ${result.model} (${result.runtime_version}).`
                : `Модель готова: ${result.model} (${result.runtime_version}).`);
            this.showMessage(
                result.already_running
                    ? `Модель «${model.display_name}» уже запущена.`
                    : `Модель «${model.display_name}» запущена.`,
                'success'
            );
        } catch (error) {
            this.showMessage(`Не удалось запустить модель: ${this.errorMessage(error)}`);
            this.addLog('Запуск модели завершился ошибкой.');
        } finally {
            await this.loadStatus();
            await this.updateOpenCodeConfig();
        }
    },

    async switchModel(modelId, button) {
        const model = this.models.find(item => item.id === modelId);
        if (!model) {
            this.showMessage('Модель больше не найдена в текущем списке. Просканируйте папку ещё раз.');
            return;
        }
        if (button) {
            button.disabled = true;
            button.textContent = 'Переключение…';
        }
        this.showMessage('Останавливаем текущую модель…', 'info');
        try {
            await TauriAPI.invoke('stop_runtime');
            this.showMessage('Запускаем выбранную модель…', 'info');
            await TauriAPI.invoke('start_runtime', { modelId });
            this.addLog(`Переключено на модель: ${model.display_name}.`);
            this.showMessage(`Модель «${model.display_name}» запущена.`, 'success');
        } catch (error) {
            this.showMessage(`Не удалось переключить модель: ${this.errorMessage(error)}`);
            this.addLog(`Переключение на модель ${model.display_name} завершилось ошибкой.`);
        } finally {
            await this.loadStatus();
            await this.updateOpenCodeConfig();
        }
    },

    async stopRuntime(button = document.getElementById('btn-stop-dashboard')) {
        const dashboardButton = document.getElementById('btn-stop-dashboard');
        if (dashboardButton) dashboardButton.disabled = true;
        if (button) button.disabled = true;
        this.showMessage('');
        try {
            await TauriAPI.invoke('stop_runtime');
            this.addLog('Модель остановлена.');
            this.showMessage('Локальная модель остановлена.', 'success');
        } catch (error) {
            this.showMessage(`Не удалось остановить модель: ${this.errorMessage(error)}`);
        } finally {
            await this.loadStatus();
            await this.updateOpenCodeConfig();
            const state = this.status?.runtime_state;
            if (dashboardButton) {
                dashboardButton.disabled = !['ready', 'starting', 'loading'].includes(state);
            }
        }
    },

    async copyUrl() {
        const url = document.getElementById('gateway-url-input').value;
        if (!url) {
            this.showMessage('Адрес API ещё не загружен.');
            return;
        }
        try {
            await navigator.clipboard.writeText(url);
            this.showMessage('Адрес API скопирован.', 'success');
        } catch (error) {
            this.showMessage(`Не удалось скопировать адрес: ${this.errorMessage(error)}`);
        }
    },

    async toggleToken() {
        const input = document.getElementById('gateway-token');
        const button = document.getElementById('token-toggle');
        if (input.type === 'text') {
            this.hideToken();
            return;
        }
        try {
            input.value = await TauriAPI.invoke('get_api_token');
            input.type = 'text';
            button.textContent = 'Скрыть';
            button.setAttribute('aria-expanded', 'true');
        } catch (error) {
            this.showMessage(`Не удалось получить токен: ${this.errorMessage(error)}`);
        }
    },

    hideToken() {
        const input = document.getElementById('gateway-token');
        const button = document.getElementById('token-toggle');
        if (!input || !button) return;
        input.value = '';
        input.type = 'password';
        button.textContent = 'Показать';
        button.setAttribute('aria-expanded', 'false');
    },

    async copyToken() {
        try {
            const token = await TauriAPI.invoke('get_api_token');
            await navigator.clipboard.writeText(token);
            this.showMessage('Токен скопирован в буфер обмена.', 'success');
            this.addLog('Токен API скопирован в буфер обмена.');
        } catch (error) {
            this.showMessage(`Не удалось скопировать токен: ${this.errorMessage(error)}`);
        }
    },

    saveSettings() {
        const theme = document.getElementById('theme-select').value;
        try {
            localStorage.setItem('fluxaibot-theme', theme);
            this.applyTheme(theme);
            this.addLog('Тема оформления сохранена.');
            this.showMessage('Тема оформления сохранена на этом устройстве.', 'success');
        } catch (error) {
            this.showMessage(`Не удалось сохранить тему: ${this.errorMessage(error)}`);
        }
    },

    getSavedTheme() {
        return localStorage.getItem('fluxaibot-theme') || 'dark';
    },

    applyTheme(theme) {
        const selected = theme === 'light' ? 'light' : 'dark';
        document.documentElement.setAttribute('data-theme', selected);
        const select = document.getElementById('theme-select');
        if (select) select.value = selected;
    },

    async collectDiagnostics() {
        const output = document.getElementById('diagnostics-output');
        const button = document.querySelector('[data-action="collect-diagnostics"]');
        button.disabled = true;
        try {
            const status = await TauriAPI.invoke('get_status');
            output.textContent = JSON.stringify(status, null, 2);
            this.showMessage('');
            this.addLog('Диагностическая сводка обновлена.');
        } catch (error) {
            this.showMessage(`Не удалось собрать диагностику: ${this.errorMessage(error)}`);
        } finally {
            button.disabled = false;
        }
    },

    formatBytes(bytes) {
        const value = Number(bytes);
        if (!Number.isFinite(value) || value < 0) return 'Размер неизвестен';
        const locale = window.FluxAiBotI18n.getLocale();
        const isMegabytes = value < 1024 ** 3;
        const formatter = new Intl.NumberFormat(locale, {
            style: 'unit',
            unit: isMegabytes ? 'megabyte' : 'gigabyte',
            unitDisplay: 'short',
            minimumFractionDigits: isMegabytes ? 1 : 2,
            maximumFractionDigits: isMegabytes ? 1 : 2
        });
        return formatter.format(value / (isMegabytes ? 1024 ** 2 : 1024 ** 3));
    },

    errorMessage(error) {
        return typeof error === 'string' ? error : error?.message || String(error);
    }
};

window.app = app;

document.addEventListener('DOMContentLoaded', () => {
    app.init().catch(error => {
        app.showMessage(`Не удалось загрузить интерфейс: ${app.errorMessage(error)}`);
    });
});

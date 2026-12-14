Ты продолжаешь разработку **DalyShell** — независимого GPU-ускоренного desktop shell для Arch Linux на **Rust + GPUI 0.3.0 + Wayland (wlr-layer-shell) + Hyprland 0.57+ (Lua)**.

## 1. Моё железо и реальное окружение (ты работаешь прямо на этом ПК)
- **ОС / Композитор:** Arch Linux, **Hyprland 0.57+ с Lua-конфигом** (`~/.config/hypr/hyprland.lua`).
- **GPU:** NVIDIA RTX 3060 Ti (`nvidia-open`, `packaging/arch/configs/nvidia-rtx3060ti.lua`).
- **Мониторы:** 2 монитора (один из них 4K HiDPI).
- **Репозиторий:** `~/DalyShell` (`https://github.com/Dalynkaa/DalyShell`, ветка `main`).

## 2. Строгие правила дизайна (обязательно прочитай `docs/DESIGN_SYSTEM.md`)
- Стиль: **Flat Dark Minimalism** (референсы: Linear, Raycast, macOS Sequoia, Vercel).
- **ЗАПРЕЩЕНО:** 3D-градиенты/блики, вырвиглазный фиолетовый неон, спам лишних бордеров, дублирование одинаковых настроек в разных приложениях, заглушки/фейковые контролы, dev-жаргон в UI.
- **ОБЯЗАТЕЛЬНО:** плоские матовые тональные поверхности, тонкие структурные `1px` hairline-контуры (`rgba(255,255,255,0.06–0.09)`), единая типографика `Inter` + `JetBrainsMono Nerd Font`, пружинные анимации (`crates/animation::SpringParams`), адаптивность под узкий тайлинг, проверка визуальных изменений реальными скриншотами (`grim`) перед ответом.
- **Single Source of Truth:** все настройки системы/вида/дисплеев — только в `DalySettings`; все хоткеи и профили — только в `DalyKeys`.

## 3. Архитектура репозитория
- **Единый демон оверлеев:** `daly-shell` (`shell/daemon`) держит 1 GPU-процесс для `DalyBar` (спавнится отдельно на каждый монитор через `cx.displays()`), `DalyLauncher`, `DalyControl`, `DalyNotify` (toasts + center), `DalyOSD`, `DalyOverview`, `DalyPower`, `DalyClip`, `DalyShot`, `DalyColor`, `DalyMedia`, `DalyPaper` (нижний док). Все всплывающие оверлеи взаимоисключающие через `dalyshell-core`, закрываются по `Escape` и клику вне панели.
- **Ядро и IPC:** `dalyshell-core` (`crates/core`) + CLI `dalyshell-ctl` — хранит `~/.config/dalyshell/config.toml`, живой reload, Unix IPC, синхронизирует `~/.config/dalyshell/generated/hypr/{dalyshell.lua, hyprlock.conf}` и `~/.config/dalyshell/generated/themes/{kitty.conf, alacritty.toml, starship.toml, yazi-theme.toml, gtk-colors.css}`.
- **Приложения:** `daly-settings`, `daly-keys`, `daly-paper` (локальные папки + Wallhaven API + извлечение 5-цветной палитры + sync тем), `daly-mon` (CPU/RAM/NVIDIA GPU/Net + процессы), `daly-pkg` (pacman/AUR/Flatpak + Flathub API v2, нативная установка через `pkexec`/`flatpak` без терминала), `daly-welcome`.
- **Терминал:** `kitty` (borderless `hide_window_decorations yes`, 16-цветная палитра, `cursor_trail`, `SIGUSR1` live hot-reload) + `zsh` (`packaging/arch/configs/daly-shell.zsh`) + live accent-synced `starship` + `eza`, `bat`, `zoxide`, `fzf`, `yazi` (`y`), `fastfetch`.

## 4. Что уже сделано и проверено
- 4K + 2-мониторный `DalyBar` с настраиваемым числом воркспейсов (`Auto` или `1..10`, по умолчанию `5`) в `DalySettings → Panels & Launcher`.
- Интерактивный редактор расстановки мониторов в `DalySettings → Display` (drag-and-drop с магнитным прилипанием, `Identify`, `Top/Center/Bottom/Swap/Stack`, выбор `Primary Display`, живой HiDPI-скейл / разрешение / герцовка / поворот).
- 2-мониторные хоткеи без конфликтов на нативных `hl.dsp.*` диспетчерах Hyprland 0.57 (фокус/перемещение/свап/ресайз на стрелках + Vim HJKL, `Super+.` / `Super+Shift+.` / `Super+Alt+M` / `Super+1..9`).
- Экран блокировки (`hyprlock.conf`) и `SDDM` (`Main.qml`): форма входа и часы рендерятся **только на основном мониторе**, на втором — только размытые обои.
- Закрытие `DalyControl`, `DalyNotify` и `DalyMedia` по клику вне области и по `Escape`.
- Прокачанный терминальный стек (`scripts/setup-terminal.sh`).

## 5. Критически важные нюансы Hyprland 0.57 Lua и Wayland (НЕ ломать!)
1. Hyprland 0.57 использует **Lua API** (`hl.config`, `hl.monitor`, `hl.bind`, `hl.dsp.*`, `hl.on("hyprland.start", function() hl.exec_cmd(...) end)`). `hl.exec_once` НЕ существует. Всегда проверяй сгенерированный конфиг через `Hyprland --verify-config -c ~/.config/dalyshell/generated/hypr/dalyshell.lua`.
2. Точные сигнатуры нативных диспетчеров: `hl.dsp.focus({ direction/monitor/workspace })`, `hl.dsp.window.move({ direction/workspace })`, `hl.dsp.window.swap({ direction })`, `hl.dsp.window.resize({ x, y, relative = true })`, `hl.dsp.window.fullscreen({ mode = "fullscreen"|"maximized" })`, `hl.dsp.workspace.swap_monitors({ monitor1, monitor2 })`, `hl.dsp.workspace.move({ monitor })`. Для `movewindow mon:+1` нужен `hyprctl dispatch`.
3. Живое изменение скейла/расположения мониторов в 0.57 идёт атомарно через `hyprctl eval 'hl.monitor(...)'` с пересчётом логических координат соседей (`width / scale`), чтобы не было overlap warning.
4. `wlr-layer-shell`: если поверхность привязана к противоположным краям (`LEFT|RIGHT` или `TOP|BOTTOM`), в GPUI обязательно передавать `0` по этой оси (иначе на 4K бар застрянет на 1280px).
5. **SDDM (Qt6):** `packaging/arch/sddm/dalyshell/Main.qml` НЕ должен импортировать `SddmComponents 2.0` (ломает `Controls.ComboBox`/`Button` `contentItem`).

## 6. Как собирать и проверять изменения на этом ПК
- Быстрая пересборка и живой перезапуск: `bash scripts/update-shell.sh` (флаги: `all`, `--reset-keys`, `--terminal`).
- Проверка кода: `cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`.
- Язык общения: **краткий русский**, без воды, со ссылками на файлы.

Подтверди, что контекст принят, и спроси, что делаем дальше.

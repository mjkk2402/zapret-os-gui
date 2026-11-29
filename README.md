# ⚡ Zapret OS / Zapret UI

> Современная графическая оболочка для Windows поверх [Flowseal/zapret-discord-youtube](https://github.com/Flowseal/zapret-discord-youtube).

[![Tauri v2](https://img.shields.io/badge/Tauri-v2-24c8db?style=flat-square&logo=tauri)](https://tauri.app/)
[![React](https://img.shields.io/badge/React-18-61dafb?style=flat-square&logo=react)](https://react.dev/)
[![Rust](https://img.shields.io/badge/Rust-backend-dea584?style=flat-square&logo=rust)](https://www.rust-lang.org/)
[![Windows](https://img.shields.io/badge/Windows-10%2F11-0078d4?style=flat-square&logo=windows)](https://www.microsoft.com/windows)

**Zapret OS** — лёгкое desktop-приложение с киберпанк-интерфейсом для управления ядром `winws.exe`, стратегиями обхода и сопутствующими системными настройками. Вместо набора командных файлов пользователь получает единый центр управления, встроенную диагностику и понятный поток логов.

> ⚠️ Проект предназначен для технических и исследовательских целей. Соблюдайте законодательство вашей страны, правила используемых сетей и лицензии компонентов.

## ✨ Возможности

- **Киберпанк-интерфейс** — безрамочное окно на Tauri v2, тёмная индиго-графитовая тема, акцентные неоновые градиенты, анимации состояния и системный трей.
- **Автоматическая загрузка ядра** — получение актуального релиза и распаковка компонентов `bin/`, `lists/` и стратегий из [Flowseal/zapret-discord-youtube](https://github.com/Flowseal/zapret-discord-youtube).
- **Автоподбор стратегии** — диагностика доступности целевых доменов и последовательная проверка стратегий для выбора рабочего профиля.
- **Управление `winws.exe`** — запуск и остановка процесса без всплывающих чёрных окон консоли, просмотр состояния и потоковых логов.
- **Служба Windows** — установка, удаление и проверка статуса службы через системный `sc.exe`.
- **Game Filter** — переключение фильтра игр между режимами `disabled` и `all`.
- **IPSet Filter** — режимы `loaded`, `none` и `any`, обновление `ipset-all.txt` и hosts.
- **Обслуживание Discord** — очистка кэша Discord для устранения проблем после изменения сетевых параметров.
- **Встроенный TG WS Proxy** — управление прокси Telegram WebSocket из единого интерфейса.
- **Типизированный IPC** — связь React ↔ Rust через Tauri Commands и события для логов в реальном времени.

## 🧱 Технологический стек

- **Frontend:** React 18, TypeScript, Vite, Tailwind CSS, lucide-react.
- **Desktop shell:** Tauri v2.
- **Backend:** Rust, `reqwest`, `zip`, системные Windows-команды и управление процессами.
- **Proxy:** `tg-ws-proxy-rs`.

## 💻 Системные требования

### Для запуска готового релиза

- Windows 10 или Windows 11 (64-bit).
- Права администратора — для операций со службой Windows и отдельных сетевых настроек.
- Доступ к GitHub для первой загрузки или обновления ядра.
- Установленный [Microsoft Edge WebView2 Runtime](https://developer.microsoft.com/microsoft-edge/webview2/) — обычно уже присутствует в Windows 10/11.

### Для сборки из исходников

- Windows 10/11 x64.
- [Node.js](https://nodejs.org/) 20 LTS или новее вместе с npm.
- [Rust](https://www.rust-lang.org/tools/install) stable и Cargo.
- [Microsoft C++ Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/) с workload **Desktop development with C++**.
- WebView2 Runtime и Git.

## 🚀 Запуск из исходников

```powershell
# 1. Клонировать репозиторий
 git clone https://github.com/<ваш-профиль>/<ваш-репозиторий>.git
 cd <ваш-репозиторий>

# 2. Установить JavaScript-зависимости
 npm ci

# 3. Запустить приложение в режиме разработки
 npm run tauri dev
```

При необходимости загрузите ядро через интерфейс приложения. По умолчанию оно хранится в `%LOCALAPPDATA%\ZapretControl\zapret-core`; если рядом с приложением уже есть `zapret-core`, может использоваться эта директория. Локальное ядро не входит в репозиторий. При удалении ядра могут быть потеряны его локальные изменения и списки — сначала сохраните их.

## 📦 Сборка установщика и portable-версии

```powershell
# Проверка и production-сборка frontend
npm run build

# Проверка Rust backend
cd src-tauri
cargo check
cd ..

# Сборка Tauri-пакетов
npm run tauri build
```

Результаты появятся в `src-tauri/target/release/bundle/`:

- `nsis/*.exe` — установщик Windows NSIS;
Сам исполняемый файл находится в `src-tauri/target/release/zapret-gui.exe` (при указании `--target x86_64-pc-windows-msvc` — в `src-tauri/target/x86_64-pc-windows-msvc/release/`). Это portable-файл приложения; WebView2 Runtime и ядро Flowseal по-прежнему необходимы.

Для публикации в GitHub Releases создайте тег вида `v1.0.0` и отправьте его в репозиторий:

```powershell
git add .
git commit -m "chore: prepare release"
git push origin main
git tag v1.0.0
git push origin v1.0.0
```

Workflow GitHub Actions автоматически соберёт приложение на `windows-latest` и прикрепит NSIS-установщик и portable `.exe` к релизу.

## ⚙️ GitHub Actions

Файл `.github/workflows/release.yml` запускается при push любого тега, соответствующего шаблону `v*`. Он устанавливает Node.js и Rust, выполняет `npm ci`, собирает приложение через официальный [`tauri-apps/tauri-action`](https://github.com/tauri-apps/tauri-action) и публикует артефакты в GitHub Release.

## 🗂️ Структура проекта

```text
├── src/                       # React-интерфейс
├── src-tauri/                 # Rust backend и конфигурация Tauri
├── .github/workflows/         # CI/CD для релизов
├── package.json               # npm-скрипты и зависимости
├── package-lock.json          # зафиксированные версии npm-зависимостей
└── zapret-core/               # необязательное локальное ядро рядом с приложением, не коммитится
```

## 🔐 Примечания по безопасности

- Загружайте ядро только из официального репозитория Flowseal или из доверенного зеркала.
- Перед запуском проверяйте исходный код, разрешения и содержимое релиза.
- Не коммитьте пользовательские конфигурации, логи и локальное содержимое `zapret-core/`.
- Операции со службой Windows требуют повышенных прав и должны выполняться осознанно.

## 📄 Лицензии

Исходный код Zapret UI распространяется на условиях лицензии, указанной владельцем этого репозитория. Ядро и сторонние компоненты имеют собственные лицензии — ознакомьтесь с ними перед распространением сборок.

---

<div align="center">Built with ⚡ Tauri, Rust & React</div>

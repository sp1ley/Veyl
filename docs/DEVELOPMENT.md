# Сборка и тестирование Veyl

Нужны Rust Stable с целью `x86_64-pc-windows-msvc`, Visual Studio Build Tools с MSVC и Windows 11 SDK, WebView2 Runtime и Node.js LTS с npm.

```powershell
npm ci
npm run desktop    # запуск в режиме разработки
npm run build:windows
```

Команда `npm run build:windows` собирает программу и создаёт ZIP в папке `release`. Скрипт использует архив из кэша сборки или загружает его из [XTLS/Xray-core](https://github.com/XTLS/Xray-core/releases). Версия и SHA-256 архива и файлов зафиксированы в `src-tauri/bundled-xray.json`. В ZIP входят пустое хранилище и исходные настройки. Рабочая папка `release/data` в сборке архива не используется.

## Публикация релиза

Для распространения через встроенное обновление прикрепите готовый ZIP к стабильному [последнему релизу](https://docs.github.com/en/rest/releases/releases#get-the-latest-release) в `sp1ley/Veyl`. Для тега `v0.5.1` или `0.5.1` нужен файл `Veyl-0.5.1-windows-x64.zip` с версией EXE 0.5.1 и [контрольной суммой GitHub](https://docs.github.com/en/rest/releases/assets). Номер версии в npm, Cargo и конфигурации Tauri должен совпадать. Проверка доверяет репозиторию и GitHub API. Отдельная подпись издателя не используется.

## Тесты

Запускайте из корня проекта. Тест интерфейса использует невидимый WebView2 с временным хранилищем. Он открывает хранилище старого формата с 1000 профилями и измеряет общее время запуска и операций с группой, включая импорт, редактирование и проверку сохранённых данных.

```powershell
npm run build
cargo test --manifest-path src-tauri/Cargo.toml --locked
cargo test --manifest-path src-tauri/Cargo.toml --locked --release --features tauri/custom-protocol startup_hidden -- --ignored --nocapture
```

Для проверки чистой распаковки задайте `VEYL_BUNDLE_DIR` равным пути к папке с распакованным EXE. Команда `cargo test --manifest-path src-tauri/Cargo.toml --locked --release offline_bundle -- --ignored --nocapture` проверяет профили, настройки, хеши, Xray и базы Geo без подключения к серверам.

Для сетевых тестов укажите в `VEYL_XRAY_DIR` путь к распакованному официальному архиву Xray для Windows x64. Команда ниже проверяет конфигурацию TUN без создания адаптера, локальный прокси и передачу 8 МиБ в пяти запусках через локальный сервер VLESS. Системные параметры Windows остаются без изменений.

```powershell
cargo test --manifest-path src-tauri/Cargo.toml --locked --release engine:: -- --ignored --nocapture --test-threads=1
```

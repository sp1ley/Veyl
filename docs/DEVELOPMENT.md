# Сборка и тестирование Veyl

Нужны Rust Stable с целью `x86_64-pc-windows-msvc`, Visual Studio Build Tools с MSVC и Windows 11 SDK, WebView2 Runtime и Node.js LTS с npm.

```powershell
npm ci
npm run desktop    # запуск в режиме разработки
npm run build:windows
```

Команда `npm run build:windows` собирает программу и создаёт ZIP в папке `release`. Скрипт использует архив из кэша сборки или загружает его из [XTLS/Xray-core](https://github.com/XTLS/Xray-core/releases). Версия и SHA-256 архива и файлов зафиксированы в `src-tauri/bundled-xray.json`. В ZIP входят пустое хранилище и исходные настройки. Рабочая папка `release/data` в сборке архива не используется.

## Публикация релиза

Для распространения через встроенное обновление прикрепите готовый ZIP к стабильному [последнему релизу](https://docs.github.com/en/rest/releases/releases#get-the-latest-release) в `sp1ley/Veyl`. Для тега `v0.7.1` нужен файл `Veyl-0.7.1-windows-x64.zip` с версией EXE 0.7.1 и [контрольной суммой GitHub](https://docs.github.com/en/rest/releases/assets). Номер версии в npm, Cargo и конфигурации Tauri должен совпадать. Проверка доверяет репозиторию и GitHub API. Отдельная подпись издателя не используется.

Для определения версий Veyl отправляет `HEAD` на `https://github.com/{owner}/{repo}/releases/latest` и читает тег из заголовка `Location` для того же репозитория. Ссылки на файлы и SHA-256 для установки всегда запрашиваются отдельно через REST API. Для проверки перенаправлений четырёх репозиториев и обновления кэша запустите `cargo test --locked --manifest-path src-tauri/Cargo.toml live_discovery -- --ignored --nocapture`. Тест работает во временной папке и не скачивает архивы.

## Тесты

Запускайте из корня проекта. Тест интерфейса использует невидимый WebView2 с временным хранилищем. Он открывает хранилище старого формата с 1000 профилями и измеряет общее время запуска и операций с группой, включая импорт, редактирование и проверку сохранённых данных. Второе скрытое окно проверяет выбор сервера из трея. Тест меняет язык, проверяет настройки Kill Switch и Error, а также содержимое безопасного экспорта без скачивания файла.

```powershell
npm run build
cargo test --manifest-path src-tauri/Cargo.toml --locked
cargo test --manifest-path src-tauri/Cargo.toml --locked --release --features tauri/custom-protocol startup_hidden -- --ignored --nocapture
```

Для проверки чистой распаковки задайте `VEYL_BUNDLE_DIR` равным пути к папке с распакованным EXE. Команда `cargo test --manifest-path src-tauri/Cargo.toml --locked --release offline_bundle -- --ignored --nocapture` проверяет профили, настройки, хеши, Xray и базы Geo без подключения к серверам.

Для сетевых тестов укажите в `VEYL_XRAY_DIR` путь к распакованному официальному архиву Xray для Windows x64. Команда ниже проверяет конфигурацию TUN без создания адаптера, локальный прокси и передачу 8 МиБ в пяти запусках через локальный сервер VLESS. В тесте аварии прокси используются комплектное ядро с проверкой SHA-256 и отдельный временный ключ HKCU. Рабочие параметры прокси Windows остаются без изменений.

```powershell
cargo test --manifest-path src-tauri/Cargo.toml --locked --release engine:: -- --ignored --nocapture --test-threads=1
```

## Проверка маршрутизации

Укажите в `VEYL_XRAY_DIR` путь к `data/xray` из чистой распаковки. Для сопоставления процессов Xray нужен доступ к сведениям о владельце локального сокета.

```powershell
$env:VEYL_XRAY_DIR = Join-Path $env:VEYL_BUNDLE_DIR 'data/xray'
cargo test --manifest-path src-tauri/Cargo.toml --locked -- --include-ignored bypass:: engine::tun_test:: --test-threads=1
```

- `bundled_groups` сверяет имена групп с комплектной базой. Veyl читает только имена из `geosite.dat` через `prost`. Содержимое групп и атрибуты обрабатывает Xray.
- `direct_site_has_priority` проверяет домен, поддомен и группы GeoSite на локальном HTTP-сервере. `direct_process_has_priority` сравнивает совпадающее и постороннее имя процесса через локальный прокси и через имитацию входящего трафика TUN по TCP и UDP.
- Для проверки с реальным TUN на тестовой машине добавьте только имя клиента в список приложений. После переподключения сравните маршрут клиента и браузера для одного адреса. Затем очистите список приложений, добавьте группу сайта и повторите проверку. Для каждого шага открывайте новые соединения.

## Проверка перед выпуском

- Для проверки ZIP задайте `VEYL_ZIP` и выполните `cargo test --manifest-path src-tauri/Cargo.toml --locked --release portable_archive -- --ignored`. Отдельно запустите `offline_bundle` для чистой распаковки.
- Для проверки фильтров без их включения задайте `VEYL_XRAY_DIR` в консоли администратора. Команда `cargo test --manifest-path src-tauri/Cargo.toml --locked --release validate_wfp_transaction -- --ignored` добавляет правила в транзакцию WFP и отменяет её до фиксации. Эта проверка не измеряет фактическую блокировку трафика.
- Полную сетевую проверку TUN проводите на изолированной Windows с IPv4, IPv6 и доступом к тестовому серверу. Проверьте два семейства адресов и DNS UDP/TCP на внешнем адаптере до подключения, в туннеле, при потере сервера, принудительном завершении Xray, смене сети и переподключении. Контролируйте ранее открытые и новые соединения. Отдельно проверьте разрешённый домен, отказ UAC, ручное отключение, выход и восстановление после завершения Veyl.
- В режиме прокси без повышения прав проверьте отказ ядра при включённом и выключенном переключателе, повторный запуск на прежнем порту и возврат исходных параметров Windows. Приложения, не использующие прокси, не должны блокироваться.

Реализация использует [динамический сеанс и транзакции WFP](https://learn.microsoft.com/en-us/windows/win32/fwp/object-management), [фильтрацию ALE](https://learn.microsoft.com/en-us/windows/win32/fwp/ale-re-authorization) и [DNS-клиент Xray](https://xtls.github.io/en/config/dns.html).

# Oxide Monitor

[English version](README.md)

Легкий таскбар-монітор системи для Windows 10/11, написаний на Rust, який працює **без
драйверів і без прав адміністратора**.

**Без kernel-драйвера й без elevation за замовчуванням.** Жодної ін'єкції в Explorer,
жодного мережевого listener-а й жодної телеметрії. Джерела температур — лише opt-in:
зовнішні HWiNFO/LibreHardwareMonitor або явно ввімкнений PawnIO-хелпер для CPU.

---

## Зміст

- [Можливості](#можливості)
- [Що нового в 0.3.0](#що-нового-в-030)
- [Вимоги](#вимоги)
- [Встановлення](#встановлення)
- [Швидкий старт](#швидкий-старт)
- [Конфігурація](#конфігурація)
- [Зовнішні провайдери температур](#зовнішні-провайдери-температур)
- [PawnIO для CPU (opt-in)](#pawnio-для-cpu-opt-in)
- [Як це працює](#як-це-працює)
- [Продуктивність і ресурси](#продуктивність-і-ресурси)
- [Безпека та приватність](#безпека-та-приватність)
- [Збірка з джерел](#збірка-з-джерел)
- [Тести та гейти](#тести-та-гейти)
- [Пакування й реліз](#пакування-й-реліз)
- [Вирішення проблем](#вирішення-проблем)
- [Структура проєкту](#структура-проєкту)
- [Ліцензія](#ліцензія)

---

## Можливості

- **Віджет у таскбарі** з класичним розміром 294×35 і динамічним масштабуванням: за
  вмістом, фіксований DIP, точні пікселі; масштаб 50–300 %; пресети
  Компактний/Звичайний/Великий/ТБ; «fit to taskbar», щоб короткі таскбари й телевізори
  нічого не обрізали.
- **Мережа up/down, CPU %, RAM %, GPU %, температури CPU/GPU/NVMe, активність дисків**
  (SATA/материнська плата — через опційні провайдери); кілька GPU й дисків; per-core та
  історія у Flyout.
- **Flyout** з CPU/per-core, пам'яттю, кожним GPU, кожним диском, мережею, бейджами
  джерел і локалізованими діями; tray-іконка з локалізованим меню; `--show` показує вже
  запущений екземпляр.
- **GUI налаштувань** (`oxide-settings.exe`) для всіх секцій Config v2 з попіксельним
  Live Preview, Apply / Cancel / Reset, IPC і hot reload конфігу кожні 2 с. TOML
  залишається advanced/fallback-шляхом.
- **Автозапуск** через per-user задачу Windows Task Scheduler (`Oxide Monitor`, при вході,
  затримка 15 с, limited privileges — без admin/UAC). Живий статус видно в налаштуваннях.
- **Зовнішні провайдери температур**: HWiNFO shared memory і loopback
  LibreHardwareMonitor HTTP. Обидва вимкнені за замовчуванням і вмикаються на льоту.
- **Перевірка офіційних версій** LibreHardwareMonitor і PawnIO. LHM може підготувати
  перевірену portable-копію оновлення в `%LOCALAPPDATA%\OxideMonitor\providers\LHM`; вона
  ніколи не запускається автоматично, а зовнішній LHM не змінюється.
- **Опційний PawnIO-хелпер для CPU**: opt-in, elevation лише після явної дії Enable і UAC.
  Лише CPU Tctl/Tdie; SuperIO/SATA через PawnIO — поза межами.
- **Fluent-локалізація**: українська (типова), англійська, російська.
- **x64 release** і `cargo check --target aarch64-pc-windows-msvc` входять у гейт (без x86
  асемблера).

## Що нового в 0.3.0

0.3.0 — реліз архітектури та підтримуваності. Він зберігає продуктивність 0.2.0 і робить
код простішим для розширення:

- **Трейт `SensorProvider` і реєстр.** HWiNFO та LHM тепер реалізують невеликий трейт
  (`id`, `enabled`, `poll`, `status`, `reconfigure`, опційний `status_due`). Додавання
  бекенду більше не редагує цикл опитування, а `ExternalSensors::register` відкриває точку
  розширення. Реєстр однопотоковий за задумом, бо володіє mapped view HWiNFO.
- **Поділ `config.rs`.** Схема лишається в `config.rs`; завантаження/збереження TOML,
  міграція v1→v2, атомарний запис і resolve шляхів переїхали в `config/persist.rs`;
  тести — у `config/tests.rs`.
- **Єдині межі clamp-ів.** `MIN/MAX_POLL_INTERVAL_MS` (250–10000) і
  `MIN/MAX_GPU_POLL_MS` (250–60000) живуть у `oxide-core` і використовуються схемою,
  семплерами та GUI налаштувань, тому більше не розходяться.
- **Захист від новішої версії.** Конфіг новіший за підтримувану схему відхиляється, а не
  переписується як v2 із втратою вкладених полів.
- **Єдине джерело IPC-протоколу.** Enum-и повідомлень живуть лише в `oxide-ipc`;
  `oxide-core` зберігає DTO, framing і константи. Застарілі дублікати прибрано.
- **Ранній вихід `DisplayModel`.** Рендерер пропускає форматування й алокацію моделі, коли
  `seq` знімка, DPI та орієнтація не змінилися. Зміни конфігу/теми викликають
  `invalidate()`; preview-кадри передають `force = true`.
- **392 тести**, x64-збірка й ARM64 compile check — зелені.

Робота 0.2.0 лишається: зовнішні провайдери в окремому потоці, кеш DXGI, один збір дисків
за тік, ~3–4 пробудження/с, coalescable UI-таймер, metadata-first config watch і
відкладена перша перевірка версій.

## Вимоги

- Windows 10 або 11 (x64; ARM64 перевіряється компіляцією, фізичне ARM64-залізо ще не
  тестувалося).
- Rust stable і workload **Desktop development with C++** (MSVC linker, Windows SDK) для
  збірки з джерел.
- Для звичайної роботи права адміністратора не потрібні. PawnIO, якщо ввімкнено, потребує
  одноразового підтвердження admin/UAC для свого хелпера; сам PawnIO ставиться вручну.

## Встановлення

Завантаж останній `OxideMonitor-<version>-Setup.exe` з
[GitHub Releases](https://github.com/edhases/oxide-monitor/releases). Інсталятор
**per-user і не потребує прав адміністратора**; він ставить у
`%LOCALAPPDATA%\OxideMonitor`, створює ярлики Start Menu та uninstaller. Portable-варіант
(`oxide-monitor-<version>-win-x64.zip`) доступний у тому ж релізі.

Бінарники та інсталятор **unsigned**. Windows SmartScreen може попередити; перевір
SHA-256 з `SHA256SUMS` у релізі перед запуском. PawnIO і LibreHardwareMonitor не
бандляться.

Оновлення поверх 0.1.x зберігає `%APPDATA%\OxideMonitor` (конфіг, логи, кеш провайдерів).
Задача автозапуску переприв'язується до нового шляху при наступному запуску.

## Швидкий старт

1. Запусти **Oxide Monitor** зі Start Menu. Віджет з'явиться біля таскбара.
2. Правий клік по віджету або tray-іконці — пресети, налаштування, Flyout і вихід.
3. Відкрий **Oxide Monitor Settings**, щоб змінити розкладку, кольори, шрифти, елементи й
   провайдери.
4. Увімкни автозапуск у Settings → General, якщо віджет потрібен при кожному вході.
5. Температури CPU/материнської плати/SATA показуються як `—`, доки не ввімкнено
   провайдер; NVMe й GPU працюють без нього.

Корисні режими командного рядка:

```powershell
oxide-monitor.exe --headless --once   # один знімок сенсорів без UI
oxide-monitor.exe --headless          # три знімки, по одному за секунду
oxide-monitor.exe --show              # показати віджет уже запущеного екземпляра
oxide-settings.exe                    # GUI налаштувань (IPC або standalone)
```

## Конфігурація

- **Основний шлях:** GUI налаштувань (`oxide-settings.exe` з tray-меню або Flyout). Він
  покриває всі секції Config v2 з Live Preview і Apply / Cancel / Reset.
- **Advanced/fallback:** `%APPDATA%\OxideMonitor\config.toml` (portable: `config.toml` поруч
  з exe або `OXIDE_PORTABLE=1`). Hot reload кожні 2 с; запис через `ReplaceFileW` з `.bak`.
- `resources/config.toml` — зразок конфігурації.
- `config.general.language = "uk" | "en" | "ru"`.
- `config.general.cpu_temp_source = "auto" | "acpi" | "provider" | "off"`.
- ACPI-температура CPU — це зона платформи, а не Tctl/Tdie; UI додає `~`.
- `config.general.poll_interval_ms` — частота семплінгу (типово 1000 мс).
- `config.general.gpu_poll_ms` — інтервал idle-опитування NVML (типово 3000 мс).

Невалідний TOML не валить монітор: останній робочий конфіг лишається активним, помилка
логується один раз, а відсутній файл за можливості відновлюється з `config.toml.bak`.

### Автозапуск

`general.autostart = true` реєструє per-user задачу Task Scheduler `Oxide Monitor` (при
вході, затримка 15 с, limited privileges, без admin/UAC), яка запускає
`oxide-monitor.exe --autostart`. Вона звіряється на старті, при Settings → Apply і при
hot reload; legacy-значення `HKCU\...\Run` видаляється автоматично. Результат пишеться в
`%APPDATA%\OxideMonitor\autostart.toml` і показується в налаштуваннях.

Видалити задачу:

```powershell
Unregister-ScheduledTask -TaskName 'Oxide Monitor'
```

Деталі: [`docs/AUTOSTART.md`](docs/AUTOSTART.md).

## Зовнішні провайдери температур

Температури CPU/материнської плати/SATA можуть надходити з **HWiNFO shared memory** або
**loopback LibreHardwareMonitor**. Обидва вимкнені за замовчуванням, не потребують прав
адміністратора чи драйвера від Oxide, вмикаються на льоту й показують стан
(`connected` / `not_running` / `stale` / `error`) у налаштуваннях.

- HWiNFO: увімкни **Settings → Safety → Shared Memory Support**, запусти HWiNFO, потім
  увімкни джерело HWiNFO в налаштуваннях.
- LHM: запусти LibreHardwareMonitor, увімкни **Options → Remote Web Server → Run**
  (типово `http://127.0.0.1:8085/metrics`), потім увімкни джерело LHM. Приймаються лише
  loopback-URL.
- Автооновлення LHM опційне (`providers.lhm_auto_update`, типово вимкнене). Воно
  завантажує лише офіційні GitHub-релізи, перевіряє опублікований SHA-256, готує portable
  копію і ніколи не запускає її та не чіпає зовнішній LHM. Офіційний LHM.exe не
  підписаний Authenticode; підготовлений артефакт перевіряється за хешем і не запускається
  автоматично.

Зовнішні провайдери реалізують трейт `SensorProvider`; вбудовані reader-и HWiNFO/LHM
живуть в окремому потоці `oxide-external`, тому затримка більше не розтягує 1 Hz-каденцію
знімка. Якщо провайдер недоступний, віджет зберігає останні добрі значення, а статус
провайдера пояснює причину. Третій бекенд додається реалізацією трейта і викликом
`ExternalSensors::register`.

Деталі: [`docs/PROVIDERS.md`](docs/PROVIDERS.md).

## PawnIO для CPU (opt-in)

PawnIO — підписаний kernel-драйвер, який встановлюється й оновлюється вручну з
[`pawnio.eu`](https://pawnio.eu). Oxide Monitor ніколи його не ставить і не оновлює.

Phase 1 підтримує **лише CPU Tctl/Tdie** на AMD family 17h–1Ah. Коли `providers.pawnio`
увімкнено в налаштуваннях, монітор запускає `oxide-pawnio-host.exe` через UAC; хелпер
завантажує один hash-pinned офіційний модуль, читає температуру SMN і зупиняється на Stop,
Game Mode, виході з застосунку або втраті pipe. Монітор і налаштування лишаються
unelevated. Хелпер unsigned, тому UAC показує «Unknown publisher»; kernel-драйвери можуть
бути помічені деякими античитами. Материнська плата/SuperIO, SATA-через-PawnIO й
автооновлення драйвера не входять.

Менеджер хелпера простоює на 1 Hz і прокидається миттєво для команд Start/Stop; він ніколи
не запускає elevated-хелпер при старті монітора.

## Як це працює

```
oxide-monitor.exe (asInvoker, без admin)
  UI thread          Win32 message loop, D2D/DWrite overlay, Flyout, tray, IPC host
  oxide-sensors      мережа, CPU, пам'ять, диски, GPU, ACPI на 1 Hz
  oxide-external     HWiNFO shared memory / LHM HTTP (ізольовано)
  oxide-updates      перевірка офіційних версій (кеш 24 год, перша через 15 с)
  oxide-pawnio       opt-in менеджер хелпера (1 Hz idle, event-driven команди)

oxide-settings.exe (lazy)   egui/wgpu GUI, Live Preview, named-pipe IPC
oxide-pawnio-host.exe       opt-in elevated хелпер, один hash-pinned модуль PawnIO
```

- Кожна метрика має джерело й якість. Відсутня температура показується як `—`, ніколи не
  вигадується; застаріле значення приглушується із суфіксом `~`.
- Віджет — це layered top-level overlay, а не ін'єкція в Explorer. Він переживає
  перезапуск Explorer; `embed` експериментальний і відкочується на overlay.
- Рендер — Direct2D DC render target поверх перевикористовуваного BGRA8 DIB (без
  D3D-пристрою й без GPU wake-up) з GDI fallback. Малювання перевіряється за `seq`
  знімка.
- Конфіг має одного writer-а. GUI налаштувань говорить із монітором через named pipe
  `\\.\pipe\oxide-ui-v1` з generation/hash conflict detection; монітор лишається єдиним
  writer-ом `config.toml`.

Детальніше: [`ARCHITECTURE.md`](ARCHITECTURE.md) (design decisions),
[`docs/UI_CONTRACT.md`](docs/UI_CONTRACT.md), [`docs/IPC.md`](docs/IPC.md).

## Продуктивність і ресурси

Виміряно на машині розробки (Windows 11, x64, NVIDIA GTX 1650 + AMD iGPU, один NVMe) з
класичним віджетом 294×35 і вимкненими зовнішніми провайдерами:

| Метрика | Значення |
|---|---|
| Частота семплінгу | 1 Hz (налаштовується) |
| CPU у спокої | ≈0.3–0.7 % одного ядра на 15–30-секундних вікнах |
| Working set | ≈48 МБ |
| Private memory | ≈30 МБ |
| Потоки | 10 (5 постійних worker-ів + D2D/DWrite/threadpool) |
| Пробуджень планувальника | ≈3–4 за секунду |
| GPU wake-up | немає від рендеру (software D2D DC target); NVML опитується раз на 3 с у спокої |

Цілі з design-документа: <0.5 % одного ядра, <45 МБ working set, <30 МБ private. Короткі
вікна заміру CPU на Windows дуже «смикаються»; використовуй 20–30 с:

```powershell
$p = Get-Process oxide-monitor
$t1 = $p.TotalProcessorTime
Start-Sleep 20
$p.Refresh()
$t2 = $p.TotalProcessorTime
"CPU: {0:N2}% одного ядра" -f (($t2 - $t1).TotalSeconds / 20 * 100)
"WS: {0:N1} MB / private {1:N1} MB" -f ($p.WorkingSet64/1MB), ($p.PrivateMemorySize64/1MB)
```

Відомі компроміси:

- Температура CPU без провайдера коштує нуль, але показує `—`. Увімкнення HWiNFO/LHM додає
  витрати їхніх процесів; монітор лише читає опубліковані дані.
- PawnIO-хелпер — окремий elevated-процес і працює лише коли явно ввімкнений.
- GUI налаштувань — окремий процес і існує лише поки відкритий.
- Перша перевірка офіційних версій — через 15 с після старту; далі кеш 24 год.

## Безпека та приватність

- Типова збірка не вантажить **kernel-драйвер**, не потребує **elevation**, не відкриває
  **мережевий listener** і не надсилає **телеметрію**.
- Зовнішні провайдери read-only і вимкнені за замовчуванням; LHM-URL обмежені loopback.
- HWiNFO і LibreHardwareMonitor не бандляться і не змінюються.
- PawnIO — єдиний опційний kernel-шлях: вимкнений за замовчуванням, явно opt-in, позначений
  як anti-cheat ризик, і ніколи не ставиться/не оновлюється Oxide.
- IPC-pipe налаштувань створюється з DACL поточного користувача,
  `FILE_FLAG_FIRST_PIPE_INSTANCE` і перевіркою peer-exe у тій самій директорії.
- Бінарники unsigned; перевіряй SHA-256 з релізу.

## Збірка з джерел

```powershell
cargo build -p oxide-app -p oxide-settings
cargo run -p oxide-app
```

Release (бінарники поруч у `target\release\`):

```powershell
cargo build --release --bin oxide-monitor --bin oxide-settings --bin oxide-pawnio-host
target\release\oxide-monitor.exe
```

`oxide-pawnio-host.exe` опційний у рантаймі, але має лежати поруч з `oxide-monitor.exe`,
якщо ввімкнено PawnIO-хелпер.

## Тести та гейти

```powershell
cargo fmt --all -- --check
cargo check --workspace --all-targets
cargo test --workspace
cargo check --workspace --target aarch64-pc-windows-msvc
```

`scripts/check-all.ps1` запускає повний локальний гейт (включно з dependency isolation);
`scripts/package.ps1` збирає portable ZIP; `scripts/build-release.ps1` збирає бінарники,
ZIP, інсталятор і `SHA256SUMS`.

Зараз у наборі 392 тести (391 passed, 1 діагностичний ignored). Integration-тести, яким
потрібне реальне залізо або мережа, пропускаються, доки не задано відповідну змінну
`OXIDE_*_IT`.

## Пакування й реліз

```powershell
powershell -ExecutionPolicy Bypass -File scripts\build-release.ps1 -Version 0.3.0
```

Створює:

- `dist\OxideMonitor-0.3.0-Setup.exe` — per-user інсталятор Inno Setup (без admin)
- `dist\oxide-monitor-0.3.0-win-x64.zip` — portable-пакет
- `dist\SHA256SUMS` — хеші обох артефактів

Інсталятор завантажує Inno Setup 6.7.3 з офіційного GitHub-релізу в тимчасову portable
директорію; системна інсталяція не потрібна. Ассети релізу варто завантажувати з `dist\`
без перезбірки.

## Вирішення проблем

| Симптом | Причина / рішення |
|---|---|
| Температура CPU показує `—` | Не ввімкнено провайдер. Увімкни HWiNFO shared memory, LHM HTTP або opt-in PawnIO. NVMe й GPU — нативні. |
| Віджет зникає в грі | Fullscreen/game mode ховає overlay за задумом. Вийди з гри або вимкни Game Mode в налаштуваннях. |
| Tray-іконки не видно | Windows 11 ховає нові іконки в overflow. Закріпи її в налаштуваннях таскбара. |
| Налаштування не відкриваються | Тримай `oxide-settings.exe` поруч з `oxide-monitor.exe`. Без нього монітор відкриє `notepad.exe` для `config.toml`. |
| Правки конфігу ігноруються | Файл hot-reloadиться кожні 2 с; невалідний TOML зберігає останній робочий конфіг і логується один раз. Дивись `%APPDATA%\OxideMonitor\logs`. |
| SmartScreen попереджає | Бінарники unsigned. Перевір SHA-256 з `SHA256SUMS` перед запуском. |
| Автозапуск не спрацьовує | Перевір `Get-ScheduledTask -TaskName 'Oxide Monitor'`; Settings → General показує живий статус і може перезастосувати. |

Логи: `%APPDATA%\OxideMonitor\logs\oxide-monitor.log` (ротуються).

## Структура проєкту

| Шлях | Призначення |
|---|---|
| `crates/oxide-core` | Config v2, snapshot/metrics, display model, форматування, тема, кольори, IPC DTO |
| `crates/oxide-sensors` | Нативні семплери: мережа, CPU, пам'ять, диски, ACPI |
| `crates/oxide-gpu` | DXGI + PDH + NVML/ADLX/Level Zero |
| `crates/oxide-providers` | HWiNFO shared memory, LHM HTTP, перевірки оновлень |
| `crates/oxide-render` | Direct2D/DirectWrite рендер віджета й Flyout, DIB presentation |
| `crates/oxide-ui` | Win32 overlay host, Flyout, tray, хуки, IPC host |
| `crates/oxide-settings` | egui/wgpu GUI налаштувань і Live Preview |
| `crates/oxide-ipc` | Named-pipe протокол, безпека, conflict detection |
| `crates/oxide-autostart` | Per-user Task Scheduler |
| `crates/oxide-pawnio-host` | Опційний elevated PawnIO-хелпер |
| `crates/oxide-app` | Composition root: потоки, CLI, логування |

## Ліцензія

Код застосунку: **MIT OR Apache-2.0**. Вбудований модуль PawnIO —
**LGPL-2.1-or-later**, постачається з повідомленням і посиланням на джерела;
драйвер/інсталятор PawnIO не редоставляється. Див. `LICENSE-MIT`, `LICENSE-APACHE` і
`NOTICE.md`, а також `crates/oxide-pawnio-host/assets/`.

# Oxide Monitor 0.3.0

Lightweight, driver-free taskbar system monitor for Windows 10/11, written in Rust.

## English

### Highlights

- Classic 294×35 taskbar widget plus dynamic sizing: content-based, fixed DIP, exact
  pixels, 50–300 % scale, Compact/Normal/Large/TV presets and “fit to taskbar”.
- Network, CPU, RAM, GPU, NVMe temperatures, disk activity, multi-GPU/multi-disk
  discovery, per-core Flyout and 60-second sparklines.
- Fluent settings GUI with pixel-accurate Live Preview, Apply/Cancel/Reset, IPC and
  hot-reloaded TOML. Ukrainian (default), English and Russian UI.
- Task Scheduler autostart: per-user, at logon, 15 s delay, limited privileges — no
  admin/UAC. Live status in Settings.
- HWiNFO shared-memory and loopback LibreHardwareMonitor providers with live health
  status and official version checks. LHM can stage a verified portable update.
- Optional PawnIO CPU-temperature helper (opt-in, explicit UAC, CPU Tctl/Tdie only,
  AMD family 17h–1Ah). PawnIO is installed/updated manually from pawnio.eu.

### Architecture and maintainability in 0.3.0

- **`SensorProvider` trait and registry.** HWiNFO and LHM implement a small provider
  trait (`id`, `enabled`, `poll`, `status`, `reconfigure`, optional `status_due`).
  `ExternalSensors::register` is the extension point for a third backend; the polling
  loop no longer contains provider-specific branches.
- **`config.rs` split.** The schema stays in `config.rs`; TOML load/save, v1→v2 migration,
  atomic writes, hash and path resolution moved to `config/persist.rs`; tests moved to
  `config/tests.rs`.
- **One set of clamp bounds.** `MIN/MAX_POLL_INTERVAL_MS` (250–10000) and
  `MIN/MAX_GPU_POLL_MS` (250–60000) live in `oxide-core` and are used by the schema,
  native samplers, GPU sampler and Settings GUI.
- **Forward-version guard.** A config produced by a newer schema is rejected with a clear
  error instead of being silently rewritten as v2 and losing nested fields.
- **Single IPC protocol source.** Message enums live only in `oxide-ipc`; `oxide-core`
  keeps the DTOs, framing and constants. The stale duplicate enums were removed.
- **DisplayModel early-out.** The renderer skips formatting and allocating the display
  model when the snapshot sequence, DPI and orientation are unchanged. Config/theme
  changes still call `invalidate()`; preview frames pass `force = true`.
- 392 tests, x64 build and ARM64 compile check pass.

### Performance inherited from 0.2.0

- External HWiNFO/LHM reads run on an isolated `oxide-external` thread; a hung LHM request
  cannot delay the 1 Hz sensor tick.
- DXGI adapter enumeration is cached for 5 s; one disk collection per tick.
- Idle scheduler wake-ups: ~3–4/s instead of ~16/s.
- First official-version check is delayed by 15 s; the update thread is joined on exit.
- Coalescable UI timer; fullscreen/geometry safety checks every second tick; z-order
  safety re-raise every 5 s.
- The sensor thread checks `config.toml` metadata before reading and hashing it.
- Measured on the development machine with providers disabled: ≈0.3–0.7 % of one core,
  ≈48 MB working set, ≈30 MB private, 10 threads.

### Install

1. Download `OxideMonitor-0.3.0-Setup.exe` from the release assets.
2. Run it. The installer is per-user, installs to `%LOCALAPPDATA%\OxideMonitor`, and does
   not require administrator rights.
3. Launch **Oxide Monitor** from the Start Menu or the installer.

Portable alternative: `oxide-monitor-0.3.0-win-x64.zip`. Extract it and run
`oxide-monitor.exe`; keep `oxide-settings.exe` and `oxide-pawnio-host.exe` beside it.

Upgrading over 0.2.x/0.1.x keeps `%APPDATA%\OxideMonitor` and reconciles the autostart
task on the next launch. Uninstall from **Settings → Apps → Oxide Monitor** or the Start
Menu uninstall shortcut.

### Security and support

- The installer and binaries are **unsigned**. Verify the SHA-256 in `SHA256SUMS` before
  running. Windows SmartScreen may warn.
- Default mode loads no kernel driver, requires no elevation, opens no network listener
  and sends no telemetry.
- HWiNFO and LibreHardwareMonitor are **not bundled**; they are optional external
  providers. LHM URLs are restricted to loopback.
- PawnIO is a kernel driver and is never installed or updated by Oxide. Enabling the CPU
  helper requires a UAC prompt; some anti-cheat systems may flag kernel drivers. Use only
  if you accept that risk.
- The LHM auto-update only stages a hash-verified portable copy; it never executes it or
  modifies an external LHM installation.

### Known limitations

- ARM64 is compile-checked, not tested on physical ARM64 hardware.
- PawnIO Phase 1 is CPU Tctl/Tdie only; motherboard/SuperIO and SATA-via-PawnIO are not
  included. SATA/mainboard temperatures require an external provider.
- The official LHM executable is not Authenticode-signed; auto-update relies on the
  published SHA-256. PawnIO update is check-only (manual installer).
- The PawnIO helper is unsigned and UAC shows “Unknown publisher” until the project
  obtains a code-signing certificate.
- `ARCHITECTURE.md` is a design/decision document; the implemented shape is described in
  `README.md`.

### License

Application code: MIT OR Apache-2.0. The embedded PawnIO module is LGPL-2.1-or-later
(notices and license text are shipped with the binaries). The PawnIO driver/installer is
not redistributed.

## Українська

### Основне

- Класичний віджет 294×35 і динамічний розмір: за вмістом, фіксований DIP, точні
  пікселі, масштаб 50–300 %, пресети Компактний/Звичайний/Великий/ТБ і «fit to taskbar».
- Мережа, CPU, RAM, GPU, температури NVMe, активність дисків, кілька GPU/дисків,
  per-core Flyout і 60-секундні графіки.
- GUI налаштувань з Live Preview, Apply/Cancel/Reset, IPC і hot reload TOML.
  Українська (типова), англійська та російська.
- Автозапуск через Task Scheduler: per-user, при вході, затримка 15 с, limited
  privileges — без admin/UAC. Статус у налаштуваннях.
- HWiNFO shared memory і loopback LibreHardwareMonitor зі станом здоров'я та перевіркою
  офіційних версій. LHM може підготувати перевірену portable-копію оновлення.
- Опційний PawnIO-хелпер для CPU (явний opt-in, UAC, лише Tctl/Tdie, AMD 17h–1Ah).
  PawnIO встановлюється/оновлюється вручну з pawnio.eu.

### Архітектура й підтримуваність у 0.3.0

- **Трейт `SensorProvider` і реєстр.** HWiNFO та LHM реалізують невеликий трейт
  (`id`, `enabled`, `poll`, `status`, `reconfigure`, опційний `status_due`).
  `ExternalSensors::register` — точка розширення для третього бекенду; цикл опитування
  більше не містить провайдер-специфічних гілок.
- **Поділ `config.rs`.** Схема лишається в `config.rs`; TOML load/save, міграція v1→v2,
  атомарний запис, хеш і resolve шляхів переїхали в `config/persist.rs`; тести — у
  `config/tests.rs`.
- **Єдині межі clamp-ів.** `MIN/MAX_POLL_INTERVAL_MS` (250–10000) і
  `MIN/MAX_GPU_POLL_MS` (250–60000) живуть у `oxide-core` і використовуються схемою,
  нативними семплерами, GPU-семплером і GUI налаштувань.
- **Захист від новішої версії.** Конфіг новішого формату відхиляється з чіткою помилкою,
  а не переписується як v2 із втратою вкладених полів.
- **Єдине джерело IPC-протоколу.** Enum-и повідомлень живуть лише в `oxide-ipc`;
  `oxide-core` зберігає DTO, framing і константи. Застарілі дублікати прибрано.
- **Ранній вихід `DisplayModel`.** Рендерер пропускає форматування й алокацію моделі, коли
  `seq` знімка, DPI та орієнтація не змінилися. Зміни конфігу/теми викликають
  `invalidate()`; preview-кадри передають `force = true`.
- 392 тести, x64-збірка й ARM64 compile check проходять.

### Продуктивність, успадкована з 0.2.0

- Читання HWiNFO/LHM — в ізольованому потоці `oxide-external`; завислий LHM не затримує
  1 Hz-тік.
- DXGI-енумерація кешується на 5 с; один збір дисків за тік.
- Пробуджень у спокої ~3–4/с замість ~16/с.
- Перша перевірка офіційних версій відкладена на 15 с; update-тред джойниться при виході.
- Coalescable UI-таймер; fullscreen/geometry-перевірки раз на два тіки; z-order re-raise
  раз на 5 с.
- Сенсорний потік спершу перевіряє metadata `config.toml`, перш ніж читати й хешувати.
- Виміряно на машині розробки з вимкненими провайдерами: ≈0.3–0.7 % одного ядра,
  ≈48 МБ working set, ≈30 МБ private, 10 потоків.

### Встановлення

1. Завантаж `OxideMonitor-0.3.0-Setup.exe` з assets релізу.
2. Запусти. Інсталятор per-user, ставить у `%LOCALAPPDATA%\OxideMonitor`, без прав
   адміністратора.
3. Запусти **Oxide Monitor** зі Start Menu або відразу після встановлення.

Портативний варіант: `oxide-monitor-0.3.0-win-x64.zip`; розпакуй і запусти
`oxide-monitor.exe`, тримаючи поруч `oxide-settings.exe` і `oxide-pawnio-host.exe`.

Оновлення поверх 0.2.x/0.1.x зберігає `%APPDATA%\OxideMonitor` і переприв'язує автозапуск
при наступному старті. Видалення: **Settings → Apps → Oxide Monitor** або ярлик Uninstall.

### Безпека

- Інсталятор і бінарники **unsigned**; перевір SHA-256 з `SHA256SUMS`. SmartScreen може
  попередити.
- Типовий режим без kernel-драйвера, без elevation, без мережевого listener і телеметрії.
- HWiNFO/LibreHardwareMonitor не бандляться; LHM — лише loopback.
- PawnIO — kernel driver, Oxide його не ставить і не оновлює. Увімкнення CPU-хелпера
  потребує UAC; деякі anti-cheat можуть реагувати на kernel-драйвери.
- Автооновлення LHM лише готує перевірену portable-копію; не запускає її і не змінює
  зовнішній LHM.

### Відомі обмеження

- ARM64 перевірено компіляцією, не на фізичному ARM64-залізі.
- PawnIO Phase 1 — лише CPU Tctl/Tdie; motherboard/SuperIO і SATA через PawnIO не входять.
  SATA/mainboard — через зовнішній провайдер.
- Офіційний LHM.exe не підписаний; автооновлення покладається на SHA-256. PawnIO — лише
  перевірка версії, оновлення вручну.
- PawnIO-хелпер unsigned, UAC показує «Unknown publisher», доки не буде сертифіката.
- `ARCHITECTURE.md` — це design/decision-документ; реалізований стан описано в `README.md`.

### Ліцензія

Код застосунку: MIT OR Apache-2.0. Вбудований PawnIO-модуль — LGPL-2.1-or-later
(повідомлення й текст ліцензії постачаються з бінарниками). Драйвер/інсталятор PawnIO не
редоставляється.

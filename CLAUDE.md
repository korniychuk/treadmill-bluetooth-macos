# treadmill-bluetooth-macos

BLE-коннектор для беговой дорожки **Yesoul** под **macOS**, на **Rust**.

## Что это

CLI-утилита, которая по Bluetooth Low Energy находит беговую дорожку, подключается
к ней и читает телеметрию (скорость, наклон, дистанция). Долгосрочная цель — двусторонний
контроль (старт/стоп, задание скорости и наклона) и стабильный коннектор поверх CoreBluetooth.

## Стек

- **Rust** (edition 2024, toolchain 1.95+).
- [`btleplug`](https://github.com/deviceplug/btleplug) — кросс-платформенный BLE; на macOS работает через **CoreBluetooth**.
- `tokio` — async runtime; `tracing` — логирование; `anyhow` — ошибки.

## Delegating to the Codex subagent

When to delegate is in the global instructions, section "Coding-Agent Executor"; how (brief, flags, exit codes, review, integration, Grok fallback) is the `executor` skill — load it before launching a wrapper (`~/.claude/skills/executor/SKILL.md`). This section only adds what is specific to this repository. Follow the branch that matches who you are.

**If you are a sandboxed subagent** (`CODEX_AGENT_DEPTH` or `GROK_AGENT_DEPTH` is set; cwd is a `…_codex-<name>` / `…_grok-<name>` worktree, or the main repo in read-only research mode): do the assigned task directly and completely, then commit on your branch (research mode: just report). Never call `codex-agent.sh` / `grok-agent.sh`. The rest of this section is not for you.

**If you are the orchestrating session:**
- **Codex-executor delegation is the DEFAULT in this repo.** This overrides the global explicit-opt-in rule: no ask is needed. Apply the global criterion (expected effort, not diff size) before the first edit, then load the `executor` skill and launch; if work that meets it stays in the main thread, say why in one line.
- **Keep in the main thread here:** anything that needs the real treadmill, HR sensor or BLE radio (`cargo run -- connect|daemon|hr|zone|…`), the LaunchAgent (`scripts/install-daemon.sh`, `scripts/uninstall-daemon.sh`) and releases (`scripts/release.sh` pushes a tag).
- **Gates a brief must name:** `cargo test`, `cargo clippy`.
- **Stack:** Rust — the cargo net preset is automatic.

## Архитектура

- `src/alacritty_zoom/` — font-only Alacritty zoom while walking: `ipc.rs`
  discovers live process identities and runs bounded CLI calls; `retry.rs` verifies
  delivery; `operations.rs` persists recovery records before writes, including
  `previous_target_pt` during interrupted delta changes. `lock.rs` serializes CLI
  and daemon operations with a non-blocking advisory lock next to the DB (40 s
  async wait limit). `worker.rs` converges latest intent, retries whole-op failures,
  and rescans late processes. Walking grows; Paused/session end reverts; stepping
  off while the belt runs preserves zoom. Startup reconciles recorded processes;
  initialization failure disables only zoom. CLI status never waits for the lock.
- `src/main.rs` — точка входа и CLI (`scan` | `connect` | `daemon` | `stats` | ...).
- `src/scan.rs` — обнаружение адаптера, скан, подключение, подписка на нотификации.
  On every battery idle entry, `stop_scan_best_effort` stops native discovery
  with a `CONNECT_TIMEOUT` bound. Cancelling the scan future alone leaves
  CoreBluetooth scanning. Successful connects keep the existing discovery path.
- `src/ftms.rs` — константы Fitness Machine Service (`0x1826`) и парсинг Treadmill Data (`0x2ACD`).
- `src/hr.rs` — константы Heart Rate Service (`0x180D`) и парсинг Heart Rate
  Measurement (`0x2A37`, задача 025): u8/u16 bpm, sensor-contact флаги, RR-интервалы
  (задел под HRV, пока не используется). `bpm==0` (потеря контакта у H10) — DEBUG,
  не ошибка, кадр отбрасывается. Плюс Battery Service (`0x180F`/`0x2A19`,
  задача 026) — только Read (Polar не шлёт notify по заряду).
  `ContactTracker`/`Contact` (задача 033) — **контакт с телом ≠ BLE-линк**:
  снятый H10 держит линк и продолжает слать ~1 кадр/с с **замороженным**
  последним bpm, без `bpm==0` и без contact-битов. `observe(&m, ts_ms)` (время
  инъекцией, как `presence.rs`) даёт `Lost` по трём сигналам, в порядке
  надёжности: (1) `contact == Some(false)` — сразу; (2) **bpm не менялся
  бит-в-бит** `CONTACT_FROZEN_BPM_MS` (60с) — решающий; (3) `CONTACT_LOST_FRAMES`
  (3) подряд RR-less кадров от датчика, который RR когда-либо слал (capability
  учится из потока, не хардкодится по вендору) — быстрый, ~3с.
  RR-правила **недостаточно**: снятый H10 перемежает RR-несущие кадры
  (`10 6F FB 17`) с `00 6F` и вечно обнуляет счётчик; поэтому frozen-bpm стоит
  **выше** RR в `observe` — присутствие RR не ручается за показание,
  не менявшееся минуту. Порог 60с выбран по данным: самая длинная константная
  серия у надетого страпа — 16с, у снятого — 26 мин.
  `reset_link()` (задача 034) чистит только link-scoped улики (RR-capability,
  счётчик), но **не** часы заморозки — сердце не перезапускается вместе с
  BLE-линком. Датчик без RR и без contact-битов, но с живым (дрожащим) bpm
  детектировать нечем — остаётся `Live` до линк-таймаута (честная деградация).
  Чистый, без BLE.
- `src/recompute_hr.rs` — команда `recompute-hr [--dry-run]` (задача 034):
  проигрывает `hr_samples.raw_frame` через тот же продовый `ContactTracker` и
  удаляет сэмплы, записанные со снятого датчика (они травили `hr_summary_for` —
  наблюдалось `♥ 111/111` на целой тренировке). Шире живого демона: тот обязан
  выждать 60с окна, а replay видит будущее и хоронит **весь** константный
  прогон, включая его начало. `plan_to_fixpoint` крутит план до пустого прохода:
  удаление замороженного прогона **смыкает** соседние прогоны другого bpm, и
  объединённый может пробить порог там, где ни одна половина не пробивала (на
  живой базе сошлось за 3 прохода). Read-only по BLE, трогает только
  `hr_samples`.
- `src/speed.rs` — `CentiKmh(u16)` newtype: скорость в FTMS wire-единицах
  (0.01 km/h). Квантизация на decode/конфиг/CLI (`from_wire` / `from_kmh_f32`);
  compare/clamp — integer (`Eq`/`Ord`). Display — человекочитаемые km/h
  (`"3.2"`). Задача 054 / backlog 006; устраняет float-gap задачи 030.
- `src/control.rs` — FTMS Control Point (start/stop/speed); `set_speed(CentiKmh)`.
  Плюс `set_led(LedState)` (задача 058) — vendor write на `0xFFF2`, не Control Point.
  `Off` всегда праймится `On` + 100 мс (задача 061): прошивка реагирует только на
  переход своего LED-флага, который сбрасывается в off при power-cycle, пока
  лента физически загорается — голый `off` тогда молча no-op.
- `src/control_command.rs` — `ControlCommand` тип (`start`/`stop`/`toggle` /
  `speed:<kmh>` / `speed_step:up|down` / `led:on`/`led:off`), `Speed(CentiKmh)`,
  `SpeedStep`, `Toggle`, `Led(LedState)`; текстовый wire-формат очереди без
  schema change (задача 013/054/058/063). Relative `toggle`/`speed_step:*`
  резолвятся демоном, не CLI.
  `StartWithSpeed(CentiKmh)` uses `start_speed:<kmh>` (задача 065) and requires
  the connected daemon; bare `start` retains its wire form.
- `src/belt_intent.rs` — intent memory для relative CLI-команд (задача 063):
  last target speed + last start/stop, окно `INTENT_WINDOW` 5 с. Резолвит
  `speed_step:up|down` и `toggle` в момент execute, чтобы быстрые нажатия
  суммировались. Чистый, время инъекцией. `SPEED_STEP` = 0.1 km/h, clamp
  `[SPEED_MIN, SPEED_MAX]` (0.50–6.10). `note_speed` на каждом успешном
  speed-write (CLI / restore / default / Zone Hold); `note_run` только на
  CLI start/stop/toggle (не auto-pause).
  Start-speed intent (задача 065): a moving belt resolves to `Speed`; a recent
  Stop or stopped/unknown belt resolves to Start plus a pending target. Pending
  targets expire after 15 s, are consumed once, and clear on every recorded Stop.
- `src/led.rs` — Yesoul ambient LED strip (задача 058): `LedState` (`on`/`off`),
  `led_frame` (`F0 10 02` / `F0 10 01`), GATT `0xFFF0`/`0xFFF2`. Не FitShow-кадр
  (нет конверта `02 … xor 03`). Никогда не пишет `0xFF00`/`0xFF01`/`0xFAB*` и
  не шлёт `F0 10 00`. Чистый, без BLE. On-connect default (`led_on_connect`) —
  задача 059: loader в `src/config/led_on_connect.rs`, apply в `src/daemon/led.rs`.
- `src/presence.rs` — детекция присутствия: лента крутится, но шаги не растут →
  `AwayWhileRunning`. `observe(now, speed: Option<CentiKmh>, steps)` — время
  инъектируется (демон даёт `Instant::now()`, replay — синтез из `ts_ms`),
  единый источник 10с-away-порога; belt stopped = `CentiKmh::ZERO`.
- `src/activity.rs` — общий движок presence+credit+сегменты (`ActivityAccumulator`,
  `credit_or_hold`), которым гоняют **и** живой демон, **и** replay (задача 015) —
  сегментация идентична by construction, не форкается.
- `src/default_speed.rs` — расчётная дефолтная скорость ленты на старте
  тренировки (задача 016): `trimmed_mean_speed` (чистая, 15%-trim сверху/снизу,
  floor) + `compute_default_speed` — берёт последнюю подходящую тренировку
  (`walking_time_s` ≥ 30 мин) за всю историю и её крейсерскую скорость из
  `raw_samples`. Демон применяет её на переходе в `Walking` без pre-pause
  скорости, только если лента на заводском crawl (`≤0.8`); read-time,
  переиспользует bounded BLE-write задачи 012.
- `src/recompute.rs` — команда `recompute-segments`: проигрывает `raw_samples`
  через тот же `ActivityAccumulator` (scratch in-memory `Store` переиспользует
  `advance_baseline`+`credit_activity` verbatim) и транзакционно/идемпотентно
  перестраивает `activity_segments` из ground-truth. `daily_stats`/`raw_samples`/
  `workouts` не трогает. Read-only по BLE (задача 015).
- `src/store.rs` — SQLite (`~/Library/Application Support/treadmill-bluetooth-macos/treadmill.db`),
  дневная статистика (шаги/дистанция/время ходьбы), restart-safe дельта-накопление.
  Тренировки хранятся как порог-независимые **сегменты** (`activity_segments`,
  задача 014) — непрерывное зачтённое шагание; отображаемые тренировки
  выводятся на **чтении** чистой `merge_segments(&[Segment], gap_minutes)`, так
  что `workout_gap_minutes` меняется ретроактивно без пересчёта. `daily_stats`
  — строго календарный, не тронут. Старая таблица `workouts` оставлена архивом
  (сид сегментов из неё одноразовый, ничто в неё больше не пишет).
- `src/daemon/` — фоновый цикл (LaunchAgent; задача 055 split): авто-скан/
  коннект/реконнект + presence + toast. Подмодули: `run_loop` (outer loop +
  ScanRecovery/panic hook), `session` (`stream_with_presence` thin wiring,
  задача 053: arm → метод session-структуры → side-effect), `state`
  (`DaemonState` + tolerate/persist), `watchdog`, `commands` (control queue),
  `speed` (restore/default writes), `led` (on-connect strip write, задача 059),
  `hr` (spawned HR connect), `config` (hot-reload effects), `zone_write`
  (`ZoneWrite` → BLE). Открывает/продлевает
  **сегмент** активности на зачтённом шаге и закрывает его (in-memory
  `current_segment=None`) в presence-переходе при уходе из `Walking` (задача 014);
  на resume после паузы авто-восстанавливает pre-pause скорость ленты через
  `control.rs` (bounded BLE-write, см. `docs/tasks/012`).
  `try_apply_start_speed` (задача 065) takes precedence over restore/default at
  countdown completion (`Paused → Walking`), consumes the default attempt even
  on failure, and opens the Zone Hold override only after a successful write.
  Единственный владелец BLE-линка: команды управления (`tm speed`/`start`/`stop`/
  `toggle`/`speed up|down`) от CLI идут через SQLite-очередь `control_commands` и
  исполняются здесь на живом подключении (задача 013/063). Relative `toggle` и
  `speed_step:*` резолвятся в `commands.rs` через `BeltIntent` + live speed;
  CLI напрямую открывает BLE только если демон не держит линк, и **не** для
  relative-команд (им нужны телеметрия и intent memory).
  Авто-пауза простаивающей ленты (задача 020): если `AwayWhileRunning` длится
  дольше `auto_pause_minutes` (дефолт 5, `0` — выкл.), демон шлёт `Stop` (тот же
  bounded Control-Point round-trip), лента гаснет своим встроенным shutoff'ом;
  решение в `AutoPause` (`due` / spell latch), shell пишет Control Point.
- `src/auto_pause.rs` — `AutoPause` (задача 053/020): away-spell, one-shot fire,
  retry cooldown; время инъекцией.
- `src/treadmill_link.rs` — `TreadmillLink` (задача 053): silence clock
  (`silence_deadline` / absolute `sleep_until`), speed history + cruising,
  pause/resume memory, once-per-session default-speed flag, last decoded live
  speed `Option<CentiKmh>` (задача 063; сбрасывается с сессией).
- `src/hr_session.rs` — `HrSession` (задача 053/025/033): HR link + contact +
  battery + connect latch; `link_up` paired with shell `hr_notifications`;
  invariant `hr_connected=false ⇒ last_bpm=None`.
- `src/zone_session.rs` — `ZoneSession` (задача 053/027): phase machine,
  pure `tick` → `ZoneWrite` (decision/effect split), override window, snapshot;
  config-reload effects as method receivers of `ConfigDelta` (задача 052).
  Пульс (задача 025): второй, независимый BLE-линк (HR-датчик, напр. Polar
  H10). Коннект/реконнект — best-effort на **отдельной spawned-таске**
  (`spawn_hr_connect_attempt`), чтобы скан (до 15с, нормальный исход когда
  датчик не надет) не блокировал телеметрию дорожки; результат приходит через
  `mpsc`-канал. Живой стрим `0x2A37` — отдельная ветка в том же `select!`,
  свой bounded timeout (10с) — пропажа датчика не роняет цикл дорожки.
  Сэмплы пишутся в `hr_samples`, снапшот (`hr_connected`+`last_bpm`+`last_bpm_ts`)
  — в `daemon_status` вместе с остальным heartbeat'ом.
  Порог свежести bpm в `tm widget`/`tm status` — свой, `HR_STALE_THRESHOLD_S`
  (15с, `main.rs`), а не `WATCHDOG_STALE_THRESHOLD_S` (95с = scan+connect+запас):
  тот размерен под «демон повис», и застывший на полторы минуты пульс — ложь.
  Потеря контакта (задача 033) — **не** потеря линка: кадр гоняется через
  `hr::ContactTracker`, при `Lost` сэмпл **не пишется** (иначе замороженный bpm
  травит `hr_summary_for` — наблюдалось `♥ 111/111` на целой тренировке),
  `hr_connected`/`last_bpm`/`last_bpm_ts` сбрасываются, `WARN` — один раз на
  переход, а BLE-линк и заряд **сохраняются**: датчик вернули на грудь → RR
  вернулись → мгновенный `Live` без 15-секундного рескана. Трекер сбрасывается
  вместе с остальным HR-состоянием при реальной потере линка.
  Заряд батареи датчика (задача 026): читается один раз сразу при коннекте
  (в том же spawned-таске) + адаптивно перечитывается — раз в 60 мин, раз в
  30 мин при заряде ≤20% (`hr_battery_poll_interval`, чистая функция). Опрос
  не про экономию батареи H10 (single-byte read ничтожен на фоне её ~400ч
  ресурса) — просто чтобы не делать бесполезную работу. Сбрасывается при
  потере HR-линка вместе с остальным HR-состоянием.
  Живость (задачи 018, 031): два независимых сторожа. (1) Арм `select!` с
  **абсолютным** дедлайном `sleep_until(last_telemetry_at + NOTIFICATION_TIMEOUT)` —
  20с молчания `0x2ACD` → graceful reconnect. Именно `sleep_until`, а не
  `timeout(...)`: `select!` пересоздаёт future каждой ветки на каждой итерации,
  и relative-timeout сбрасывался бы соседними ветками (`command_tick` — 1с,
  HR-кадры — ~1/с), т.е. не срабатывал бы никогда. (2) `Watchdog` на отдельной
  таске — рестарт процесса через launchd. Его `touch()` едет на `State::persist()`
  (любая ветка цикла) и сторожит **живость event-loop** (`WATCHDOG_STALE_THRESHOLD`,
  120с); отдельный `touch_telemetry()` вызывается **только** на разобранном
  `0x2ACD` и сторожит поток дорожки (`STREAMING_STALE_THRESHOLD`, 30с, пока
  `streaming`). Смешивать их нельзя: надетый Polar шлёт ~1 кадр/с, и общий
  `touch()` держал бы тайт-порог вечно свежим (симптом задачи 031 — залипший
  `connected` после выключения дорожки).
- `src/power.rs` — IOKit power source and sleep notifications, plus the RAII
  `SleepAssertion` for `PreventUserIdleSystemSleep` (06a).
- `src/daemon/run_loop.rs` — `PowerGate` records both AC polarities, refreshes
  the real source on wake and independently watches config mtime. Reconcile
  at loop top, power events and idle/connected config ticks. Only
  `should_scan(on_ac, scan_on_battery)` gates discovery. Power changes leave
  active sessions connected. `tm status` describes `ac_scanning`,
  `battery_scanning` and `battery_idle`.
- `src/keep_awake.rs` — `KeepAwake` grants one initial connection credit,
  re-armed only by credited steps. `SleepPrevention` lives across sessions
  in the outer loop and releases the assertion before treadmill disconnect.
  The exclusive 10-minute grace applies on AC and battery. Evaluate on
  connect, positive walking credits, a 30 s session tick and session end.
- `src/config/scan_on_battery.rs` and `src/commands/battery_scan.rs` — load
  and edit the opt-in battery discovery flag without opening BLE.
- `src/notify.rs` — нативные macOS-уведомления (`mac-notification-sys`,
  чистый Rust, без Swift в рантайме) с иконкой и именем "Treadmill";
  toast'ы presence/goal, компактный форматтер длительности `humanize_short`.
- `src/goals.rs` — дневные step-goal вехи: загрузка порогов `goals = [...]`
  из `config.toml` (TOML, задача 023), присвоение tier'ов (1–3), чистая
  функция «какие пороги праздновать сейчас». Path/mtime файла — в
  `src/config/file.rs`.
- `src/step_reminders.rs` loads recurring reminder blocks and detects daily
  step milestones crossed by a credit. The daemon renders and sends the toast.
- `src/config/` — per-user TOML-слой (задача 023): `file.rs` (path/symlink/
  mtime/`write_atomic`/`read_config_value`/`upsert_top_level_key`) + один
  файл на top-level ключ. `load_workout_gap_minutes()` (`workout_gap.rs`) —
  read-time порог склейки сегментов в тренировки из того же `goals.json`
  (задача 014, дефолт 15). `load_auto_pause()` (`auto_pause.rs`) — порог
  авто-паузы простаивающей ленты из того же файла (задача 020, дефолт 5 мин,
  `0` — выключено), `None` = выключено.
- `src/commands/json.rs` + `src/store/export.rs` — локальный JSON-экспорт
  (задача 068): `tm stats --json [--all]`, `tm samples --after-id N --limit N`.
  Read-only SQLite (`Store::open_readonly`, без миграций/создания), без BLE;
  store отдаёт типизированные строки, wire-контракт (`schema_version`) — только
  в `commands/json.rs`. Пагинация по `id`, не по `ts_ms`. Логи tracing — в stderr.
- `src/logger.rs` — сырой JSONL-лог телеметрии (source-of-truth параллельно с SQLite).
- `src/store.rs` (доп., задача 025) — `hr_samples` (индекс по `ts_ms`, не по
  `session_id` — агрегаты джойнят по временному окну тренировки/дня) +
  `hr_summary_for(from, to)`: `♥ avg/max` = trimmed-mean (переиспользует
  `default_speed::trimmed_mean_speed`) / p95 (устойчив к единичному спайку).
  `None` при < 10 сэмплов в окне. Плюс `hr_battery_pct` в `daemon_status`
  (задача 026, `Option<i64>`, ALTER-колонка). Плюс `hr_samples_ordered` +
  `delete_hr_samples` (задача 034) — ground-truth для `recompute-hr`.
- `src/zone_hold/` — **Zone Hold** (задача 027; split 055): HR-адаптивная
  подстройка скорости под целевую пульсовую зону. Чистый модуль, без
  BLE/времени внутри. Подмодули: `mod` (типы/resolve/re-exports),
  `controller` (`next_speed`/`warmup`/`safety_force_reduce`), `config`
  (load/parse `[zone_hold]`), `cli_config` (`upsert_zone_hold_keys`/
  `replace_zones`). `hrmax_tanaka`, `resolve_zone_bpm` (`hrmax`/`karvonen`,
  не смешиваются), `ZoneHoldConfig` (absent-тихо/invalid-WARN как `src/config/`),
  контроллер `band`/`center` (deadband, шаг, кламп — время и bpm инъекцией),
  `safety_cap_bpm`, `classify_position` (below/in/above для виджета).
  `ZoneDef.id` — стабильный идентификатор зоны (явный `id = "..."` в
  `[[zone_hold.zones]]` либо slug из `name`), `target_zone` принимает и число
  (1-based индекс), и id/имя-строку (`ZoneSelector::{Number,Id}`), `find_zone`
  резолвит: точный id → точное имя → подстрока имени, регистронезависимо; CLI
  пишет в конфиг канонический `id`, а не то, что ввёл оператор —
  переименование/реордер зон не ломает таргет.
  Демон (`daemon/`) держит per-session `ZoneHoldPhase`
  (`Ramp`→`Hold`, `Frozen`/`Grace` на сходе/возврате с ленты) и гоняет
  коррекцию тем же bounded speed-write (задача 012) на presence-тиках;
  safety-cap форсит уменьшение/`Stop` независимо от обычного цикла. Снапшот
  (`zone_hold_active`+`_phase`+`_target_lo/hi`+`_last_speed`+`_position`) —
  в `daemon_status`. CLI `tm zone on/off/setup/limits/target/list/add/edit/
  remove/mode` (без аргумента — статус); `on`/`setup` — интерактивный
  онбординг возраста; `list` — таблица всех зон (id, bpm-диапазон,
  max_speed) с меткой текущего таргета; `add`/`edit`/`remove` — интерактивные
  промпты (та же пара `prompt_*`-хелперов, что онбординг) поверх
  `zone_hold::replace_zones` — перезаписывают весь блок `[[zone_hold.zones]]`
  целиком (у array-of-tables нет стабильного якоря для точечного патча, как
  у скалярных ключей в `upsert_zone_hold_keys`); `add` материализует
  дефолтные 5 зон явно, если кастомных ещё не было, `edit` не даёт менять
  `id` (на него может ссылаться `target_zone`), `remove` не даёт удалить
  последнюю зону.
  Выключение (задача 032): `tm zone off` прилетает в демон как **hot-reload
  конфига**, а не как смена фазы, поэтому одного `zh_phase != Off` мало —
  живой `Ramp` возвращал скорость оператора к своей цели ещё долго после
  `enabled=false` (до следующего presence-перехода или рестарта). Три рубежа:
  явный `disengage_zone_hold` в ветке reload, гейт `should_run_zone_hold(enabled,
  phase)` на call site и ранний `return` в самой `zone_hold_tick` (функция,
  пишущая в Control Point, проверяет свой enable-флаг сама).
  `tm widget` — поле `HR_ZONE` (below/in/above/пусто, красится только в
  `walking` при активном контроллере); `tm status` — строка Zone Hold.
  `next_speed` / clamp-сравнения — на `CentiKmh` (задача 054): wire-скорости
  сравниваются integer'ом; representation gap задачи 030 устранён by
  construction. `MIN_SPEED_CHANGE = CentiKmh(5)` (0.05 км/ч) остаётся
  **controller deadband** (политика «не дёргай ленту из-за мелочи»), не
  float-glue. `ZoneSession::tick` принимает `Option<CentiKmh>` и молча
  пропускает тик, если в FTMS-фрейме скорости нет (легитимный
  `MORE_DATA`-сплит) — подстановка нуля читалась бы как «лента встала».
- `src/config/show_speed.rs` / `src/config/file.rs` (доп., задача 029) —
  `load_show_speed()` (top-level `show_speed`, тот же absent-тихо/invalid-WARN
  стиль, дефолт `false`) + `upsert_top_level_key(path, key, value)` — line-based
  апдейт **top-level** ключа (не секции — ключ должен стоять до первого
  `[section]`, иначе невалидный TOML), тем же приёмом, что
  `zone_hold::upsert_zone_hold_keys`, но без секционного якоря. `src/store/`/`src/daemon/` — снапшот живой
  скорости ленты `last_speed_kmh`+`last_speed_ts` в `daemon_status`
  (`Option<f64>`/`Option<i64>` millis, ALTER-колонки), зеркалит `last_bpm`/
  `last_bpm_ts` (задача 025) — обновляется на **каждом** телеметрическом
  сэмпле независимо от Zone Hold (в отличие от `zone_hold_last_speed`,
  который `None`, пока контроллер не активен), сбрасывается при
  дисконнекте дорожки. `tm widget` — 12-е TSV-поле `speed_kmh`, уже
  отформатированное (`widget_speed_field`+`format_speed_kmh` в `main.rs`):
  округление до 0.1 half-up, `.0` отбрасывается (`3kmh`, не `3.0kmh`);
  пусто, если `show_speed` выключен, сэмпл протух, или скорость `0`
  (лента стоит). CLI `tm speed-widget on/off` (без аргумента — статус) —
  не `tm speed` (та уже занята заданием целевой скорости ленты через
  Control Point). tmux-виджет — текстовая нотация без иконки (набор
  Nerd Font спидометров не читался однозначно, решение оператора): число
  обычным цветом состояния, `kmh` — приглушённым, как день-тотал у
  остальных метрик.

## Liveness matrix (инвариант, задачи 031/035/038/053)

Не смешивать эти «живости» — каждый сигнал кормит свой контур и имеет
**своего** владельца-структуру (задача 053), чтобы новая фича не переиспользовала
чужой сброс таймера:

| Сигнал | Что значит | Кормит | Владелец |
|---|---|---|---|
| Event-loop progress | `persist()` / любой arm | `Watchdog::touch` (hang → exit) | Shell + `Watchdog` |
| Treadmill telemetry | decoded `0x2ACD` | `connected`, `touch_telemetry`, widget speed | `TreadmillLink` |
| HR BLE link | stream open | reconnect / battery | `HrSession` |
| HR body contact | meaningful bpm | `hr_samples`, widget ♥, zone bpm input | `HrSession` (отдельно от link) |
| Credited steps | Positive walking credit persisted | Idle sleep prevention | `KeepAwake` across sessions |
| Config intent | `enabled` flags | phase machines (zone, auto-pause) | `ZoneSession` / `AutoPause` (+ `config_apply`) |

Правила: absolute `sleep_until` для silence в `select!` (не relative `timeout`);
`hr_connected=false` ⇒ `last_bpm=None`; Zone Hold bpm только если sample fresh
(≤15s). Диагностика: `tm doctor`.
Construct intervals once outside each `select!` loop, including the idle
config and connected keep-awake ticks. Check scan policy between attempts
so a config tick never cancels an in-flight scan.

### Ops: BLE scan wedged (`start filtered BLE scan`)

Live 2026-07-11: after connect, **btleplug** can panic on a background thread
(`Got descriptors for a characteristic we don't know about`) without killing the
process; subsequent scans fail instantly with `err=start filtered BLE scan`.
**Fixed by задача [051](docs/tasks/051-ble-scan-auto-recover.md)** (закрыла
backlog [009](docs/backlog/009-btleplug-panic-wedges-ble-scan.md)): panic
fail-fast hook (exit 101), typed `ScanStartFailed` + `ScanRecovery` — recycle
адаптера после 3 подряд, exit 87 после 2 recycle; launchd KeepAlive
перезапускает. Exit-коды форензики: 86 watchdog, 87 scan-wedge, 88 persistent
DB failure, 101 panic. Ручной рычаг, если что-то новое всё же заклинит:

```bash
launchctl kickstart -k "gui/$(id -u)/com.korniychuk.treadmill-bluetooth-macos.daemon"
```

Wake the treadmill console if it stopped advertising. Reliability tasks
035–047: done; smoke notes [048](docs/tasks/048-live-smoke-035-047.md).

## Протокол

Большинство дорожек отдают стандартный GATT-профиль **FTMS** (Fitness Machine Service, `0x1826`).
Предполагаем его как основной путь. Vendor LED strip на `0xFFF0`/`0xFFF2` — задача 058
(research 007); остальные vendor-каналы — см. `docs/research/`.

Ключевые UUID:
- `0x1826` — Fitness Machine Service
- `0x2ACD` — Treadmill Data (notify)
- `0x2AD9` — Fitness Machine Control Point (write/indicate) — задел под управление
- `0x2ADA` — Fitness Machine Status (notify)
- `0x180D` — Heart Rate Service (задача 025, напр. Polar H10)
- `0x2A37` — Heart Rate Measurement (notify)
- `0x180F` — Battery Service (задача 026)
- `0x2A19` — Battery Level (read)
- `0xFFF0` — Yesoul vendor LED service (задача 058)
- `0xFFF2` — LED write (`F0 10 02` on / `F0 10 01` off; no reply expected)

## Команды

```bash
cargo run             # = scan: перечислить BLE-устройства рядом (диагностика)
cargo run -- connect  # подключиться к первой FTMS-дорожке и стримить данные
cargo run -- daemon    # фоновый режим: авто-коннект + presence + toast (для интерактивной проверки)
cargo run -- stats     # статистика за сегодня; `stats --all` — за все дни
cargo run -- stats --json [--all]  # то же JSON-документом (задача 068)
cargo run -- samples --after-id 0 --limit 1000  # страница raw_samples в JSON (без BLE)
cargo run -- status    # состояние демона/дорожки/HR/zone (read-only, без BLE)
cargo run -- doctor    # матрица живости для диагностики (задача 038; без BLE)
cargo run -- widget    # компактный TSV текущей тренировки для status-bar виджета; пусто если дорожка off (см. docs/tasks/009)
cargo run -- recompute-segments  # пересобрать activity_segments из raw_samples (без BLE, идемпотентно; docs/tasks/015). Откажет, если демон жив (задача 044).
cargo run -- recompute-hr        # вычистить hr_samples, записанные со снятого датчика (без BLE, --dry-run; docs/tasks/034). Откажет, если демон жив.
cargo run -- default-speed  # показать расчётную дефолтную скорость на старте тренировки (без BLE; docs/tasks/016)
cargo run -- hr        # диагностика: подключиться к HR-датчику, печатать заряд + live bpm (docs/tasks/025,026)
cargo run -- zone      # Zone Hold: статус (без аргумента) или on/off/setup/limits/target/list/add/edit/remove/mode (docs/tasks/027)
cargo run -- alacritty-zoom  # status/probe; on | off | pt <value> | preview | reset (docs/tasks/062)
cargo run -- battery-scan [on|off]  # show or change discovery on battery (06a, no BLE)
cargo run -- speed-widget  # показ живой скорости в виджете: статус (без аргумента) или on/off (docs/tasks/029)
cargo run -- start [--speed <kmh>] / stop / toggle  # лента через очередь демона (toggle = задача 063)
cargo run -- speed <kmh|up|down>    # абсолютная цель или ±0.1 relative (задача 063)
cargo run -- led on|off    # ambient LED strip via daemon queue or direct BLE (задача 058)
cargo run -- led default   # on-connect strip default: status (no arg) or off|on|none (задача 059)
cargo run -- discover / sniff / fitshow-probe / fitshow-set  # reverse-engineering helpers (FitShow framing in fitshow.rs)
cargo run -- --help    # полный список команд
cargo test             # юнит-тесты
cargo clippy           # линт
RUST_LOG=debug cargo run  # подробные логи (env-filter)

scripts/install-daemon.sh    # собрать, подписать, поставить LaunchAgent (авто-старт при логине)
scripts/uninstall-daemon.sh  # снять LaunchAgent (данные в Application Support не трогает)
scripts/build-icon.sh        # перегенерировать macos/AppIcon.icns из SF Symbol (см. generate-icon.swift)
scripts/release.sh 0.2.0     # выпустить релиз: бамп версии + дата CHANGELOG + коммит + тег + пуш → Release-workflow (задача 024)
```

## CI / Release

GitHub Actions, оба на `macos-latest`: `ci.yml` (gate на push→main и PR;
`test`-джоб fail-fast: `fmt --all --check` → `clippy --all-targets -D warnings` →
`build` → `test`) и `release.yml` (на тег `v*`). Перед `git push` прогнать локальный
mirror того же порядка — **fmt валится чаще всего** и скипает остальное. Полная
карта (шаги, watch-команды, пакетирование релиза): **[docs/ci.md](docs/ci.md)**.

Короткий алиас `tm` — симлинк на release-бинарь в `~/.bin` или `~/.local/bin`
(что уже в `PATH`; иначе `~/.local/bin` + подсказка `export PATH`; задача 067,
`scripts/cli-link.sh`), чтобы
звать `tm stats` / `tm status` откуда угодно. Его **создаёт/обновляет
`install-daemon.sh` и снимает `uninstall-daemon.sh`** (переопределяется через
`LINK_DIR`/`LINK_NAME`, `LINK_NAME=""` — пропустить). Симлинк указывает на
артефакт сборки, поэтому подхватывает свежий бинарь после каждого rebuild.
Вручную (без демона): `ln -sfn "$PWD/target/release/treadmill-bluetooth-macos" ~/.bin/tm`.

## Конфиг (per-user)

Код слоя — `src/config/` (`file.rs` + один модуль на top-level ключ);
`src/goals.rs` владеет только step-goal доменом (`Goal` / `load_goals` /
`assign_tiers` / `thresholds_to_celebrate`). Конфиг (цели, gap, авто-пауза,
Zone Hold) — **per-user**, живёт **не в этом
репо**, а в домашней директории: **`~/.config/treadmill-bluetooth-macos/config.toml`**
(`$HOME`-anchored, работает под launchd). **TOML** (задача 023, был JSON
`config.json`/`goals.json`) — ради комментариев: дефолты в примере видны
закомментированными строками. Формат — см. `config/config.example.toml`:
`goals = [8000, 10000, 12000]` + опциональные `workout_gap_minutes` /
`auto_pause_minutes` / `scan_on_battery` / `show_speed` / `led_on_connect` /
`alacritty_zoom` / `alacritty_zoom_pt` / `[[step_reminders]]` (06b) / `[zone_hold]` (задача 027, см.
`src/zone_hold/` выше — секцию обычно пишет `tm zone on`/`setup`, не
руки). Опциональный
`workout_gap_minutes` (задача 014, дефолт 15) —
read-time порог: соседние сегменты активности с разрывом ≤ него показываются
одной тренировкой; меняется ретроактивно (без пересчёта). Опциональный
`auto_pause_minutes` (задача 020, дефолт 5, `0` — выключено) — сколько лента может
крутиться `AwayWhileRunning` (человек сошёл) до того, как демон поставит её на
паузу; дальше лента гаснет своим встроенным механизмом. Опциональный
`show_speed` (задача 029, дефолт `false`) — показ живой скорости ленты
(км/ч) в tmux-виджете; обычно управляется через `tm speed-widget on`/`off`,
не руки. Опциональный `led_on_connect` (задача 059, `"off"` | `"on"`,
absent/`"none"` — ничего не делать) — состояние ambient LED strip, которое
демон переотправляет на каждом коннекте (W2 Pro включает ленту после
power-cycle с розетки; приложение делает то же). Обычно `tm led default
off`/`on`/`none`, не руки; hot-reload подхватывает ключ, пишет в ленту
только на следующем коннекте. Отсутствует/битый ключ →
дефолт (absent — тихо, т.к. `widget` читает раз в 2 с; невалидное значение →
WARN). `alacritty_zoom` (default `false`) enables walking font automation;
`alacritty_zoom_pt` (default `0.625`, finite `0 < pt ≤ 8`) sets the added points.
Use `tm alacritty-zoom on|off`, `pt <value>`, `preview`, or `reset`; hot reload
updates the active session within 5 s, and `off` restores fonts directly. Manual
⌘=/⌘- blocks automation until ⌘0. Only `font.size` is overwritten: other runtime
keys survive, but the restored base remains pinned until Alacritty restarts.

`scan_on_battery` (default `false`) allows discovery while unplugged.
`tm battery-scan on` resumes scanning within 5 s while idle. `off` returns
to battery idle at the next scan boundary (~30 s). The setting costs extra
battery when enabled. It does not wake a sleeping Mac or prevent forced
lid-close sleep. Walking sleep protection requires no config key.

`[[step_reminders]]` (06b) is an optional array of recurring daily step reminders.
Each block accepts `start_steps`, `every_steps`, `text`, and optional `enabled`.
The daemon reloads the list while connected.

Резолвинг (задача 023, один путь): env `TREADMILL_CONFIG` →
`$HOME/.config/.../config.toml` → вшитые дефолты `[8000,10000,12000]` (JSON- и
legacy-env-фолбэки задачи 021 убраны). Нет файла — норма (INFO + дефолты); битый
файл — WARN. Каждый пользователь приносит свой файл (например, симлинком из
личного dotfiles-репо). Правки **подхватываются на лету без рестарта** (задача
017): демон следит за mtime `config.toml` и перечитывает цели **и** порог
авто-паузы при изменении
(≤5 с, только когда файл реально менялся). `workout_gap_minutes` и так read-time
(ретроактивен). Что **сейчас загружено в демоне** и когда он последний раз читал
файл — видно в `tm status` (задача 022): демон пишет снапшот загруженного
конфига (цели + авто-пауза + время чтения) в `daemon_status`, `status` его
печатает; `workout_gap_minutes` показывается отдельно как read-time. Мгновенно
применить всё равно можно рестартом (`launchctl kickstart -k` или переустановка). Tier (яркость toast'а) — из ранга по возрастанию: низший порог →
tier 1. Каждая цель празднуется ровно раз в день (local date, restart-safe через
таблицу `goal_celebrations`). См. `docs/tasks/011-...md`.

## Заметки по macOS

- Первый запуск запросит разрешение на Bluetooth (CoreBluetooth). Без него скан пуст.
- Адресов устройств на macOS нет — идентификатор это непрозрачный system UUID.

## Конвенции

- Комментарии в коде — только на английском.
- Логируем аномалии/edge cases, а не happy path.
- Держим файлы маленькими и однонаправленными; парсинг протокола отдельно от транспорта.
- Docs-first: перед задачей — заметка в `docs/tasks/`, после — обновить затронутые доки.
- **Cyan = конфигурируемое** (задача 057): в human-readable выводе read-команд
  и confirmation-строках write-команд значение, которое оператор может поменять
  в `config.toml`/через `tm ...`-сеттер, красится голубым (ANSI 36) через
  `commands::common::highlight_config`. Строго значение, не подпись; живое/
  вычисленное состояние (bpm, phase, power mode, computed speed) — без цвета.
  Гейт `color_enabled()` (TTY + `NO_COLOR`) — пайпы/скрипты/`tm widget` TSV
  получают чистый текст. Красим padded-колонки только pad-then-colour (ANSI-
  байты не должны попадать в `{:<N}`).

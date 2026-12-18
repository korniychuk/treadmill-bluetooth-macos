# 06a — Scan on battery (`tm battery-scan`) + keep the Mac awake while walking

> **Status: done** (2026-12-18) — battery scan, reconnect and grace release verified live; clamshell step 6 skipped by the operator (D11 unverified, accepted residual). **Class:** feature · **Priority:** high (lost walks).
> **Profile:** J2 V3 R2 P2 S1 — two daemon components (power gating in the run
> loop, an IOKit sleep assertion owned across sessions) on the live daemon path;
> decisive acceptance needs battery power, the real treadmill and macOS sleep.
> **Route:** design review on Astra, implementation on Astra (operator decision
> 2026-12-18, overrides the V3 → session row), code review on Fable, fixes in the
> orchestrating session.
> **Design review:** Astra high r1 NO-GO (8 P1, 5 P2) → all accepted and folded in
> (D1–D12, tests, mutation statement); see «Review log».
> Builds on [006](006-status-power-hooks-workout-splitting.md) (battery idle),
> [017](017-hot-reload-goals-config.md) (config hot reload),
> [023](023-migrate-config-to-toml.md) (TOML config),
> [029](029-speed-widget-display.md) (`upsert_top_level_key` + toggle CLI pattern).

## Implementation note

The daemon now reconciles discovery policy through `PowerGate`, stops native
scans on battery idle entry and keeps a single `SleepPrevention` owner across
sessions. Step evidence follows successful walking credits. The CLI, status
and whitespace-tolerant config edits are in place. Battery, treadmill and
clamshell checks remain with the operator after integration.

## Incident (2026-12-17/18, evidence for every decision below)

Two ~20-minute walks (2.5 km/h, started with the remote) were lost: no samples
in `raw_samples`, nothing on the dashboard. Daemon log
(`~/Library/Logs/treadmill-bluetooth-macos/daemon.log`):

| Walk (local, UTC+8) | Mac state in the log | Why nothing was recorded |
|---|---|---|
| 17.12 20:00–24:00 | `switched to battery with no active connection — going idle` at 20:xx; then `WillSleep`/`DidWake` and `Adapter powered off` | On battery the daemon does not scan by design (006); the Mac also idle-slept (`pmset` battery `sleep 1`) |
| 18.12 10:00–12:00 | AC restored 23:49, then `WillSleep` right away; `Adapter powered off` every ~1–3 min until 10:58 | Lid closed with an external monitor; the system slept anyway (the monitor slept → clamshell idle sleep) |

The operator asked: “on battery, can I do something by hand so the treadmill
connects?” — today: no. `tm connect` does not write SQLite; a daemon restart
re-reads the battery state and idles again. Both walks were backfilled by hand
(`activity_segments` + `daily_stats` + 40 ingest minutes) on 2026-12-18.

## Goal

1. **`scan_on_battery`** — an opt-in top-level config key (bool, default `false`)
   plus a CLI toggle `tm battery-scan [on|off]` (no argument = status). When on,
   the daemon scans for the treadmill on battery exactly as on AC. Hot reload:
   turning it on while idling on battery starts scanning within
   `CONFIG_RELOAD_INTERVAL` (5 s); turning it off while scanning on battery
   returns to idle at the next scan-cycle boundary (≤ one cycle, ~30 s), and the
   native BLE scan is actually stopped on idle entry.
2. **Keep awake while walking** — while a treadmill session is connected **and**
   the operator credited steps recently, the daemon holds an IOKit
   `PreventUserIdleSystemSleep` assertion so idle sleep (battery `sleep 1`,
   clamshell with a sleeping external display) cannot cut a walk. Applies on AC
   and on battery. Always on (no config key). Bounded: no state holds it without
   fresh step evidence for longer than the grace.

## Decisions

Evidence tags: (a) incident/measurement or code read, (b) review-raised,
(c) hypothesis.

- **D1 (a, b)** — Power gating is one pure function
  `should_scan(on_ac: bool, scan_on_battery: bool) -> bool` (`on_ac || scan_on_battery`).
  **`on_ac` always records the real power source**: every `AcPowerChanged(x)`
  arm assigns `on_ac = x` (both polarities, in the idle loop, the scanning
  branch and the session), every `DidWake` arm re-reads `power::is_on_ac_power()`.
  Today the scanning branch ignores `AcPowerChanged(true)` (`run_loop.rs:314`
  “already scanning on AC”) — with battery scanning that would leave
  `on_ac=false` while on AC, and a later `tm battery-scan off` would idle on AC.
  Idle/scan decisions use only `should_scan`. A connected session is never
  dropped because of power (unchanged).
- **D2 (a, b)** — One reconcile point. A small helper (e.g.
  `PowerGate { on_ac, scan_on_battery, cfg_mtime }` with
  `reload_flag_if_changed()` and `apply(&mut DaemonState)`) owns both inputs.
  It is reconciled (flag re-read if the config mtime changed, then
  `state.set_power_mode(on_ac, scan_on_battery)`) at: every outer-loop
  iteration top (before the idle-vs-scan decision — this also covers the end of
  a session), every power-event arm, and the idle loop's config tick. So the
  persisted mode is right after a session in which the flag or the power source
  changed (`session.rs:147` today persists `set_power_mode(new_on_ac)` only).
  The existing `power_mode_since` guard (bump only on an actual change) stays.
  - Idle loop: a `config_tick` arm, `tokio::time::interval(CONFIG_RELOAD_INTERVAL)`
    **constructed once outside the inner idle loop**; flag became true → reconcile,
    persist, `break` to scanning.
  - Scanning branch: the flag is re-read at the iteration top, **never** as a
    `select!` arm racing `scan::connect_treadmill`.
  - The mtime cursor is the gate's own (independent of the session's
    `goals_mtime`): two readers each keep their own `Option<SystemTime>`, a
    change is seen by both. A deleted file → flag back to the default (`false`).
- **D3 (a, b)** — Power mode label gets a third value:
  `power_mode_label(on_ac, scan_on_battery)` → `ac_scanning` |
  `battery_scanning` | `battery_idle`. No schema change (TEXT column; every
  reader — `status.rs`, `widget.rs`, `commands/json.rs` — passes unknown text
  through). `tm status` rendering is extracted into a pure
  `describe_power_mode(&str) -> &str` (tested): `battery_scanning` →
  `on battery, scanning (battery-scan on)`. The `battery_idle` hint line gains
  ``…, or `tm battery-scan on` ``.
- **D4 (a)** — Config loader `src/config/scan_on_battery.rs`, same shape as
  `show_speed.rs`: `ScanOnBatterySetting::{Configured(bool), Invalid, Unset}`,
  pure `read_scan_on_battery(path)`, `load_scan_on_battery() -> bool`
  (absent → quiet default `false`; invalid → WARN with the offending value and
  the expected type; mtime-gated so the WARN fires once per edit).
  `DEFAULT_SCAN_ON_BATTERY = false`.
- **D5 (a)** — CLI `tm battery-scan [on|off]`, pattern of `tm speed-widget`
  (`src/widget.rs::run_speed_widget`): `on`/`off` →
  `upsert_top_level_key(path, "scan_on_battery", "true"|"false")` + confirmation
  with the value highlighted (`highlight_config`, 057); no argument prints the
  current value (cyan). `tm status` prints `battery scan: on|off` (value cyan)
  next to the power-mode line. Dispatched before the adapter is opened (no BLE).
- **D6 (a, b)** — **`upsert_top_level_key` fix (baseline bug, all toggles).**
  It matches the literal prefix `"{key} ="`, so a hand-written `key=false` or
  `key  = false` is not found and a duplicate key is inserted → invalid TOML
  (every reader then falls back to defaults). Match a top-level line whose
  trimmed text is `key`, optional whitespace, `=` (not a longer key such as
  `scan_on_battery_x`). Tests: replaces `key=false`, `key = false`,
  `  key   =false`; does not touch `key_other = 1`; still inserts before the
  first `[section]`.
- **D7 (a, b)** — **Stop the native scan on idle entry (baseline bug).**
  `scan::connect_treadmill` calls `start_scan` and never `stop_scan` (neither on
  success, timeout nor cancellation by a `select!` arm), so CoreBluetooth keeps
  scanning after the daemon “goes idle” on battery. On every transition into the
  battery idle loop call a new `scan::stop_scan_best_effort(&adapter)`
  (bounded by `CONNECT_TIMEOUT`, WARN on error/timeout). Do not change the
  scan's own success path (a connected peripheral does not need discovery, but
  touching it widens the diff; recorded as a residual). HR discovery
  (`daemon/hr.rs`) runs only inside a connected session — out of scope.
- **D8 (a, b)** — Keep-awake policy is a pure struct `KeepAwake` (new
  `src/keep_awake.rs`, time injected like `presence.rs`/`auto_pause.rs`),
  **owned by `run_loop` across sessions** (not per session), so reconnect churn
  cannot renew it:
  - Activity evidence = **a sample that credited steps > 0** (the same credit
    that feeds `daily_stats`), not the presence label: presence can stay
    `Walking` on speedless frames (`presence.rs:102`), steps cannot be credited
    without movement.
  - `on_connect(now)` grants one connect credit (activity at `now`) **only if
    armed**; the credit is re-armed only by step evidence. A console left on
    with a stopped belt that drops/reconnects every 20 s gets one grace total.
    Initial state: armed.
  - `on_steps(now)` → activity at `now`, re-arm connect credit.
  - `decide(now, connected: bool) -> KeepAwakeDecision::{Hold, Release}`:
    Hold iff `connected && now - last_activity < KEEP_AWAKE_GRACE` (10 min,
    exclusive). Not connected → Release.
  - Rationale for 10 min: live 2026-12-18 a connected console with a stopped belt
    stopped telemetry after ~10 min (standby); pauses (water, phone) fit.
- **D9 (a, b)** — Evaluation cadence: `decide` runs on **every credited sample**,
  on connect, on session end (connected=false), and on a dedicated
  `keep_awake_tick` (`interval(30 s)`, constructed once outside the session's
  `select!` loop) so expiry happens even when no samples arrive (DB-skip
  branches, silence before the 20 s timeout). The guard is dropped at session
  end in `run_loop` right after `stream_with_presence` returns, **before**
  `disconnect_best_effort` (which can hang for hours, 007). Release latency ≤
  grace + 30 s.
- **D10 (a, b)** — IOKit RAII guard `SleepAssertion` (hand-rolled bindings next
  to the existing ones in `power.rs`, IOKit already linked):
  `IOPMAssertionCreateWithName(type, kIOPMAssertionLevelOn (255), name, &mut id: u32)`
  with `type = "PreventUserIdleSystemSleep"` and a reason name, both `CFString`s
  alive through the call. The guard is constructed **only on success**
  (`kIOReturnSuccess`), is not `Clone`, and `Drop` calls `IOPMAssertionRelease(id)`
  exactly once (WARN on a non-success return). Create failure → WARN with the
  return code; the policy keeps saying Hold and the next evaluation retries at
  most once per tick (no per-sample retry storm). INFO only on acquire/release
  transitions with the reason (`steps`/`connect credit`/`grace expired`/
  `session ended`). Process death releases the assertion (OS reclaims); no IOKit
  timeout backstop (more FFI, no extra bound beyond D9).
- **D11 (c)** — `PreventUserIdleSystemSleep` is expected to stop the clamshell
  sleep seen on 18.12 (the external display sleeping triggers *idle* system
  sleep). Hypothesis; live acceptance step 6 checks it. Lid closed **without** an
  external display is a forced sleep no assertion prevents (residual).
- **D12 (a)** — An already sleeping Mac cannot notice a new walk: keep-awake only
  protects a walk that started while the Mac was awake and connected (residual;
  `scan_on_battery` + an awake Mac is the operator's lever).

## Plan

1. `src/config/scan_on_battery.rs` + `config/mod.rs` export + tests (D4).
2. `upsert_top_level_key` key matching + tests (D6).
3. `should_scan`, `power_mode_label(on_ac, scan_on_battery)`,
   `DaemonState::set_power_mode(on_ac, scan_on_battery)`, `DaemonState::new`
   seeded with both; the `PowerGate` reconcile helper (D1–D3).
4. `run_loop.rs` wiring: D1/D2 arms, loop-top reconcile, D7 stop on idle entry,
   `KeepAwake` + `Option<SleepAssertion>` ownership and session-end release (D8/D9).
   If `run_loop.rs` grows past ~750 LOC, extract the battery idle loop into
   `src/daemon/power_idle.rs` (no behavior change).
5. `src/keep_awake.rs`: `KeepAwake` (tested) + `SleepAssertion`.
6. `session.rs`: on-credit `on_steps` + `decide`, `keep_awake_tick` arm,
   power arm reconcile via the gate (D2). The session receives
   `&mut KeepAwake` + `&mut Option<SleepAssertion>` (or a small owner struct).
7. CLI `tm battery-scan` (`main.rs` + handler next to `run_speed_widget`),
   `describe_power_mode` + `tm status` lines (D3/D5).
8. Docs: `CLAUDE.md` (architecture bullets for new modules, config section,
   command list, the D7 scan-stop note), `config/config.example.toml`
   (commented `# scan_on_battery = false` + one line of why), `README.md`
   command list, `CHANGELOG.md` `[Unreleased]` (`Added` + `Fixed` for D6/D7),
   this doc's status.

## Tests (witnesses)

- `should_scan`: `(true,false)→true`, `(false,false)→false`, `(false,true)→true`.
- `power_mode_label`: all three labels; `describe_power_mode`: all three + unknown passthrough.
- `read_scan_on_battery`: `Configured(true)`, `Configured(false)`, `Unset`,
  `Invalid` (wrong type), `Invalid` (malformed TOML).
- `upsert_top_level_key`: the D6 cases.
- `PowerGate` (pure part): AC restored while battery-scanning then flag off →
  still scans; flag on while idle → scans; flag off on battery → idle; mode label
  follows each step.
- `KeepAwake`: connect credit → Hold, Release at exactly `KEEP_AWAKE_GRACE`;
  steps keep Hold; reconnect churn without steps → no second credit (Release
  stays after the first grace); steps re-arm the credit; `connected=false` →
  Release.

## Mutation statement

- Mutation: `should_scan` — `on_ac || scan_on_battery` → `on_ac` → red at the `(false,true)→true` witness.
- Mutation: `power_mode_label` — `battery_scanning` branch returns `battery_idle` → red at the three-label witness.
- Mutation: `describe_power_mode` — drop the `battery_scanning` arm → red at its rendering witness.
- Mutation: `read_scan_on_battery` — `Configured(b)` → `Configured(false)` → red at `Configured(true)`.
- Mutation: `upsert_top_level_key` — revert to the literal `"{key} ="` prefix → red at the `key=false` witness.
- Mutation: `PowerGate` — ignore `AcPowerChanged(true)` while scanning → red at the AC-restored witness.
- Mutation: `KeepAwake::decide` — `<` → `<=` → red at the exact-grace Release witness.
- Mutation: `KeepAwake::on_connect` — ignore the armed flag → red at the reconnect-churn witness.

## Live acceptance (orchestrating session + operator, after integration)

1. `scripts/install-daemon.sh`; unplug power; `tm status` → `battery_idle`.
2. `tm battery-scan on` → within 5 s `tm status` shows
   `on battery, scanning (battery-scan on)`; treadmill console on → `connected`.
3. Walk ≥ 2 min: `pmset -g assertions | grep treadmill` shows the
   `PreventUserIdleSystemSleep` assertion; steps land in `tm stats`.
4. Stop the belt, leave the console on: the assertion is released ≤ 10.5 min
   after the last credited step (or at session end, whichever is first).
5. `tm battery-scan off` while not connected on battery → idle within one scan
   cycle; plug AC while battery-scanning, then `off` → status stays `ac_scanning`.
6. (D11) Clamshell + external display, walk with the display asleep: the session
   continues (no `WillSleep` in the log during the walk).

## Live acceptance — result (2026-12-18, operator walking, W2 Pro + Polar)

| Step | Observed | Result |
|---|---|---|
| 1 | Unplugged mid-walk: session stayed `Walking`, assertion `treadmill walking session` held, status `battery_idle`, steps kept landing | ✅ |
| 2 | `tm battery-scan on` → status `on battery, scanning (battery-scan on)` within ~5 s | ✅ |
| 3 (connect on battery) | `launchctl kill SIGTERM` on battery, flag on → reconnected in 6 s, assertion re-acquired (`connect credit`) | ✅ |
| 5 (flag off) | flag off + restart on battery → `on battery with discovery disabled — going idle`, no reconnect, no assertion; flag on → `scan_on_battery enabled by config reload`, reconnected in 4 s | ✅ |
| — | Steps across both outages: console counter 281 → 320 over a 26 s gap, credited after reconnect (daily 5121 → 5194) | ✅ |
| 4 (release ≤ 10.5 min after the last step) | Stepped off, auto-pause stopped the belt, console left on: last step 19:47:50 → `releasing idle sleep assertion reason="grace expired"` 19:57:59 (10 min 9 s); console power-off timer 20:01:21 → session ended, no re-acquire | ✅ |
| 5b (AC restored while battery-scanning, then off) | covered by the unit witness only | pending |
| 6 (clamshell + external display) | **skipped by the operator decision (2026-12-18)**: not tested, D11 stays a hypothesis; revisit only if a walk is lost with the lid closed and an external display attached | skipped |

## Review log

- **Design r1 — Astra high, NO-GO, 8 P1 / 5 P2** (run `06a-design-r1`). All accepted:
  AC restore ignored while battery-scanning → D1; stale mode after a connected
  session / flag edit → D2; native scan never stopped → D7; duplicate TOML key in
  `upsert_top_level_key` → D6; reconnect churn renews grace → D8 connect credit
  + cross-session ownership; stale `Walking` on speedless frames → D8 step
  evidence; transition-only evaluation / boundary contradiction → D9 tick +
  exclusive grace; label witness misses rendering → D3 `describe_power_mode`.
  P2 mutation-proof gaps → «Mutation statement». Not taken: an IOKit assertion
  timeout backstop (D10 rationale).
- **Implementation** — Astra high (run `06a-impl`): `a67c403` + `4a2d496` (fmt);
  318 tests, all eight mutation-statement witnesses red under their mutation.
- **Code r1 — Fable, GO, 0 P1 / 1 P2 / 2 P3**, fixed inline in the orchestrating
  session: P2 retry/release rules of `SleepPrevention` untested → `IdleSleepGuard`
  seam + `failed_acquire_retries_once_per_tick_and_session_end_releases`
  (red with the retry gate removed); P3 no INFO when a config reload starts
  battery scanning → INFO line; P3 quoted top-level key (`"key" = …`) duplicated
  by `upsert_top_level_key` → matched, witness case added. Observations accepted
  as residuals: the assertion can outlive the session by the HR disconnect bound
  (≤ 10 s); steps then a reconnect grant a fresh connect credit (≤ ~2 graces after
  the last step, by D8); the grace counts awake time (`Instant`).

## Scope

- **Goal:** no vision line exists for power policy; the goal is “no lost walks”
  from the 2026-12-17/18 incident above.
- **Deliberately not doing:** a timed override (`tm battery-scan 30m`); a
  keep-awake config key; showing the assertion in `daemon_status`/`tm doctor`
  (visible via `pmset -g assertions` and the INFO log); preventing lid-close
  sleep; stopping discovery after a successful connect; HR discovery lifecycle;
  steps-pusher/dashboard changes.
- **Accepted residuals:** D11 clamshell protection is unverified live (operator skipped step 6, 2026-12-18; revisit if it surfaces); a forgotten `scan_on_battery = true` costs a 15 s BLE
  scan every ~30 s on battery (status shows it); lid closed without an external
  display still sleeps (D11); a sleeping Mac cannot notice a new walk (D12); the
  off-switch on battery takes up to one scan cycle (D2).
- **Built ahead:** None.

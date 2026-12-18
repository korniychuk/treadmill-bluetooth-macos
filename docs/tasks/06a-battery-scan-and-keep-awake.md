# 06a — Scan on battery (`tm battery-scan`) + keep the Mac awake while walking

> **Status: open** (2026-12-18). **Class:** feature · **Priority:** high (lost walks).
> **Profile:** J2 V3 R2 P2 S1 — two daemon components (power gating in the run
> loop, an IOKit sleep assertion in the session) on the live daemon path; decisive
> acceptance needs battery power, the real treadmill and macOS sleep.
> **Route:** design review on Astra, implementation on Astra (operator decision
> 2026-12-18, overrides the V3 → session row), code review on Fable, fixes in the
> orchestrating session.
> Builds on [006](006-status-power-hooks-workout-splitting.md) (battery idle), [017](017-hot-reload-goals-config.md)
> (config hot reload), [023](023-migrate-config-to-toml.md) (TOML config), [029](029-speed-widget-display.md)
> (`upsert_top_level_key` + toggle CLI pattern).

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
(`activity_segments` + `daily_stats` + 40 ingest minutes), see the git log of
2026-12-18.

## Goal

1. **`scan_on_battery`** — an opt-in top-level config key (bool, default `false`)
   plus a CLI toggle `tm battery-scan [on|off]` (no argument = status). When on,
   the daemon scans for the treadmill on battery exactly as on AC. Hot reload:
   turning it on while idling on battery starts scanning within
   `CONFIG_RELOAD_INTERVAL` (5 s); turning it off while scanning on battery
   returns to idle at the next scan-cycle boundary (≤ one cycle, ~30 s).
2. **Keep awake while walking** — while a treadmill session is connected **and**
   the operator walked recently, the daemon holds an IOKit
   `PreventUserIdleSystemSleep` assertion so idle sleep (battery `sleep 1`,
   clamshell with a sleeping external display) cannot cut a walk. Applies on AC
   and on battery. Always on (no config key).

## Decisions

- **D1 (a)** — Power gating becomes one pure function
  `should_scan(on_ac: bool, scan_on_battery: bool) -> bool` (`on_ac || scan_on_battery`).
  Every place in `src/daemon/run_loop.rs` that today branches on `on_ac` alone to
  idle/scan uses it: the loop-top idle decision, the idle loop's wake/AC arms, the
  scanning branch's `AcPowerChanged(false)` arm. A connected session is never
  dropped because of power (unchanged).
- **D2 (a)** — Hot reload of `scan_on_battery`:
  - Idle loop (battery, flag off): add a `config_tick` arm
    (`tokio::time::interval(CONFIG_RELOAD_INTERVAL)`) that re-reads the key only
    when `config::file::config_mtime()` changed (same mtime gate as 017/052, so
    an invalid value WARNs once per edit, not every 5 s). Flag became true → set
    the power mode, persist, `break` to scanning.
  - Scanning branch: re-read (mtime-gated) once per loop iteration **before**
    starting a scan, never as a `select!` arm racing `scan::connect_treadmill`
    (cancelling a scan mid-flight is not needed and is not tested). On battery
    with the flag now off → go idle.
  - Inside a connected session: no effect (the session is never dropped).
    The session's existing config hot reload need not know about this key.
- **D3 (a)** — Power mode label gets a third value. `power_mode_label(on_ac,
  scan_on_battery)` → `ac_scanning` | `battery_scanning` | `battery_idle`;
  `DaemonState::set_power_mode` takes both inputs. No schema change: the column
  is already TEXT. `tm status` renders `battery_scanning` as
  `on battery, scanning (battery-scan on)` and an unknown value verbatim
  (existing fallback). The `battery_idle` hint line gains
  ``…, or `tm battery-scan on` ``.
- **D4 (a)** — Config loader `src/config/scan_on_battery.rs`, same shape as
  `show_speed.rs`: `ScanOnBatterySetting::{Configured(bool), Invalid, Unset}`,
  pure `read_scan_on_battery(path)`, `load_scan_on_battery() -> bool`
  (absent → quiet default `false`; invalid → WARN with the offending value and
  the expected type). `DEFAULT_SCAN_ON_BATTERY = false`.
- **D5 (a)** — CLI `tm battery-scan [on|off]`: same pattern as
  `tm speed-widget` (`src/widget.rs::run_speed_widget`): `on`/`off` call
  `upsert_top_level_key(path, "scan_on_battery", "true"|"false")` and print a
  confirmation with the value highlighted (`highlight_config`, задача 057);
  no argument prints the current value (cyan) and, when the daemon status row
  exists, the daemon's current power mode. `tm status` prints a
  `battery scan: on|off` line (value cyan) next to the power-mode line.
- **D6 (a)** — Keep-awake policy is a pure struct `KeepAwake` (new
  `src/keep_awake.rs`, time injected like `presence.rs`/`auto_pause.rs`):
  - `on_connect(now)` — a fresh connection counts as activity (the operator just
    turned the console on).
  - `observe(now, walking: bool)` → `KeepAwakeDecision::{Hold, Release}`:
    Hold while `walking`, or while `now - last_walking_or_connect ≤ KEEP_AWAKE_GRACE`
    (10 min); Release after that. Walking again re-arms Hold.
  - Rationale for the 10 min grace: live 2026-12-18, a connected console with a
    stopped belt stopped sending telemetry after ~10 min (standby), which ends
    the session anyway; the grace covers pauses (water, phone) without keeping
    the Mac up for an abandoned console.
- **D7 (a)** — The IOKit side is an RAII guard `SleepAssertion`
  (in `src/keep_awake.rs` or `src/power.rs`, hand-rolled bindings next to the
  existing ones in `power.rs`, IOKit is already linked):
  `IOPMAssertionCreateWithName(kIOPMAssertionTypePreventUserIdleSystemSleep,
  kIOPMAssertionLevelOn, "treadmill-bluetooth-macos: walking session", &id)`,
  `Drop` → `IOPMAssertionRelease(id)`. Create failure (non-zero `IOReturn`) →
  WARN with the return code, continue without the assertion (degraded, the walk
  is still recorded while the Mac is awake). Release failure → WARN.
  Log INFO only on transitions (acquired / released with the reason), never
  per tick.
- **D8 (a)** — Ownership: `stream_with_presence` (`src/daemon/session.rs`) owns
  `KeepAwake` + `Option<SleepAssertion>` for exactly one session. It evaluates
  the policy where presence is already observed (the presence tick / transition
  path near `presence transition`, `session.rs:262`), acquires on `Hold`,
  drops on `Release`. Every exit path of the session drops the guard by
  construction (local variable → `Drop`), including `?` early returns and
  `WillPowerOff`. `walking` = presence state `Walking`.
- **D9 (c)** — `PreventUserIdleSystemSleep` is expected to stop the clamshell
  sleep seen on 18.12 (the external display sleeping triggers *idle* system
  sleep). Hypothesis; the live acceptance below checks it. Closing the lid
  **without** an external display is a forced sleep that no assertion prevents
  (accepted residual).

## Plan

1. `src/config/scan_on_battery.rs` + `config/mod.rs` export + unit tests
   (true / false / absent / wrong type / malformed file).
2. `should_scan` + `power_mode_label(on_ac, scan_on_battery)` (pure, tested);
   `DaemonState::set_power_mode(on_ac, scan_on_battery)`; `DaemonState::new`
   seeded with both.
3. `run_loop.rs`: load the key at startup; D1/D2 wiring. If `run_loop.rs`
   grows past ~750 LOC, extract the battery idle loop into
   `src/daemon/power_idle.rs` (one function returning the new `on_ac` /
   power mode), no behavior change.
4. `src/keep_awake.rs`: `KeepAwake` policy (tested) + `SleepAssertion` guard.
5. `session.rs`: D8 wiring.
6. CLI `tm battery-scan` (`main.rs` subcommand + handler next to
   `run_speed_widget`), `tm status` lines (D3/D5).
7. Docs: `CLAUDE.md` (architecture bullets for the new modules, the config
   section, the command list), `config/config.example.toml` (commented
   `# scan_on_battery = false` with one line of why), `README.md` command list,
   `CHANGELOG.md` `[Unreleased]` → `### Added`, this doc's status.

## Tests (witnesses)

- `should_scan`: `(true,false)→true`, `(false,false)→false`, `(false,true)→true`.
- `power_mode_label`: all three labels.
- `read_scan_on_battery`: `Configured(true)`, `Configured(false)`, `Unset`,
  `Invalid` (wrong type), `Invalid` (malformed TOML).
- `KeepAwake`: Hold on connect without walking; Hold while walking; Release
  after `KEEP_AWAKE_GRACE` of non-walking; Hold exactly at the grace boundary;
  re-Hold when walking resumes after a Release.
- `tm status` rendering of `battery_scanning` (if the status renderer has a
  testable seam; otherwise covered by the label test).

## Live acceptance (orchestrating session + operator, after integration)

1. `scripts/install-daemon.sh`; unplug power; `tm status` → `battery_idle`.
2. `tm battery-scan on` → within 5 s `tm status` shows
   `on battery, scanning (battery-scan on)`; treadmill console on → `connected`.
3. Walk ≥ 2 min: `pmset -g assertions | grep treadmill` shows the
   `PreventUserIdleSystemSleep` assertion; steps land in `tm stats`.
4. Stop the belt, leave the console on: the assertion is released ≤ 10 min after
   the last Walking (or with the session end, whichever comes first).
5. `tm battery-scan off` while not connected on battery → idle within one scan
   cycle.
6. (D9) Clamshell + external display, walk with the display asleep: the session
   continues (no `WillSleep` in the log during the walk).

## Scope

- **Goal:** no vision line exists for power policy; the goal is “no lost walks”
  from the 2026-12-17/18 incident above.
- **Deliberately not doing:** a timed override (`tm battery-scan 30m`); keep-awake
  config key; showing the assertion in `daemon_status`/`tm doctor` (visible via
  `pmset -g assertions` and the INFO log); preventing lid-close sleep; changing
  the steps-pusher or the dashboard.
- **Accepted residuals:** a forgotten `scan_on_battery = true` costs a 15 s BLE
  scan every ~30 s on battery (small; status shows it); lid closed without an
  external display still sleeps (D9); the off-switch on battery takes up to one
  scan cycle (D2).
- **Built ahead:** None.

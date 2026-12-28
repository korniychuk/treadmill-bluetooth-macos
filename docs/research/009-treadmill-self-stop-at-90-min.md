# 009 — Treadmill stopped by itself at exactly 90:00 of continuous run

**Status:** open, waiting for a second occurrence. Recorded 2026-12-28.
**Device:** Yesoul W2 Pro. **Software:** v0.6.0 is the latest release in the repo
(the version of the running daemon binary was not checked).
**Verdict so far:** the stop came from the treadmill side, not from the Mac.
A firmware 90-minute timer is the leading hypothesis, **not proven**: one earlier
run passed the same mark (see [Counterexample](#counterexample)).

## What happened

The operator was walking at 3.0 km/h when the belt stopped on its own, and the
treadmill powered off completely within seconds instead of its usual ~10 min.

Operator's statement: nobody pressed the remote. It was lying at the other end
of the room, out of anyone's reach.

## Timeline (2026-12-28, local time, UTC+8; session 228)

| Time | Event | Source |
|---|---|---|
| 11:27:48 | daemon connects, session 228 starts | log |
| 11:33:23 | auto-pause after 180 s away; `02 01`, then `Reset` at 11:33:28 | log, `status_events` |
| 11:35:32.5 | `tm toggle` resolved to `start`, sent by the daemon; status `04` | log, `control_commands` |
| 11:35:35.8 | countdown over, belt moves (`05 32 00`) | `status_events` |
| 11:35:36.2 | pre-pause speed restored to 3.0 km/h (`05 2C 01`), the last speed change of the run | log |
| 13:05:35.756 | first frame with `elapsed_s = 5400`, still 3.00 km/h | `raw_samples` |
| 13:05:35.932 | **`StoppedOrPausedByUser`, frame `02 01` (Stop)** | `status_events` |
| 13:05:36.1–13:05:40.2 | smooth ramp down to 0 | `raw_samples` |
| 13:05:40.249 | last telemetry frame (`elapsed_s = 5404`, 4502 m, 7960 steps) | `raw_samples` |
| 13:05:40.535 | `Reset` (`01`), last message from the device | `status_events` |
| 13:06:00 | 20 s of silence, daemon treats the link as lost | log |
| 13:06:38 → | every scan fails: `no FTMS treadmill found within 15s` | log |

Belt start to stop event: 90 min 0.16 s.

### Frames around the stop

```
time          speed  dist  elapsed  steps  raw 0x2ACD
13:05:35.223  3.00   4499  5399     7955   86242C012B01931100E500FFFFFF1715131F00
13:05:35.756  3.00   4499  5400     7956   86242C012B01931100E500FFFFFF1815141F00
13:05:35.932  -- 0x2ADA: 02 01 --
13:05:36.131  2.98   4499  5400     7956   86242A012B01931100E500FFFFFF1815141F00
13:05:36.693  2.98   4500  5401     7957   86242A012B01941100E500FFFFFF1915151F00
13:05:37.279  2.54   4500  5401     7957   8624FE002B01941100E500FFFFFF1915151F00
13:05:37.646  2.41   4501  5402     7959   8624F1002B01951100E500FFFFFF1A15171F00
13:05:38.222  1.85   4501  5402     7959   8624B9002B01951100E500FFFFFF1A15171F00
13:05:38.764  1.64   4501  5403     7960   8624A4002B01951100E500FFFFFF1B15181F00
13:05:39.123  1.25   4501  5403     7960   86247D002B01951100E500FFFFFF1B15181F00
13:05:39.663  0.85   4502  5404     7960   862455002B01961100E600FFFFFF1C15181F00
13:05:40.249  0.00   4502  5404     7960   862400002B01961100E600FFFFFF1C15181F00
13:05:40.535  -- 0x2ADA: 01 --
```

## What is ruled out

- **The daemon or CLI.** No command and no auto-pause was logged near the stop.
  The last executed command was the `toggle` at 11:35:32. `auto_pause_minutes = 3`
  could not fire: steps were counted right up to the stop. Zone Hold was off.
- **BLE loss as the cause.** Telemetry was continuous; silence began only after
  the belt had stopped.
- **A plain power cut.** The belt ramped down smoothly and the device still sent
  `Reset` after reaching zero.

## Evidence for a firmware timer

- The stop landed on the 5400th second of the device's own `elapsed_s` counter.
- All 7 earlier stops in `status_events` that the daemon did not issue carry
  `02 02` (Pause). This one is the only non-daemon stop with `02 01` (Stop).
  The table covers 2026-10-01 onwards only (90-day retention):

| Stop | Session | Frame | `elapsed_s` | Telemetry after the stop |
|---|---|---|---|---|
| 2026-11-05 19:47:42 | 185 | `02 02` | 192 | 601.1 s |
| 2026-12-19 09:51:41 | 209 | `02 02` | 1215 | 5.1 s |
| 2026-12-19 20:55:01 | 210 | `02 02` | 1274 | session went on |
| 2026-12-19 21:07:45 | 210 | `02 02` | 1694 | session went on |
| 2026-12-19 21:33:00 | 210 | `02 02` | 2848 | 4.9 s |
| 2026-12-21 04:42:12 | 212 | `02 02` | 667 | 9.2 s |
| 2026-12-28 09:33:07 | 226 | `02 02` | 1356 | 603.8 s |
| **2026-12-28 13:05:35** | **228** | **`02 01`** | **5400** | **4.3 s** |

## Counterexample

Session 170, 2026-10-22: started by the daemon at 14:51:03, passed
`elapsed_s = 5400` at 16:21:07 at a steady 2.2 km/h and kept running until a
daemon `stop` at 16:22:56 (`elapsed_s` 5508; the counter ended at 5512).

It is the only other run longer than 90 min in `raw_samples` (since 2026-07-05); the next longest is
session 196 (2026-12-02, 5387 s). So one run stopped at the mark and one did not.
Known differences: speed (3.0 vs 2.2 km/h), and session 228 had an earlier
auto-paused run on the same connection. Whether either matters is unknown.

## The fast power-off

Telemetry usually lasts ~600 s after the final stop (the built-in idle shutoff).
A tail of ≤ 8 s had occurred 10 times before (since 2026-10-01): 8 after a daemon `stop`, 2 after an
external pause. The logs cannot tell whether those were manual power-offs, so the
short tail alone does not identify the cause.

## Open questions

1. Does the belt stop at `elapsed_s = 5400` again on an uninterrupted run?
2. If there is a timer, why did session 170 pass it?
3. Which status frame does the power button (console or remote) send? If it is
   `02 01` followed by silence, it looks the same as this event.

## When it happens again

Compare the new stop with this one: `elapsed_s` at the stop, the `0x2ADA` frame,
whether a daemon command preceded it, and the length of the telemetry tail.

```bash
DB="$HOME/Library/Application Support/treadmill-bluetooth-macos/treadmill.db"
sqlite3 -readonly -header -column "$DB" "
SELECT s.session_id, datetime(s.ts_ms/1000,'unixepoch','localtime') AS stopped_at,
  hex(s.raw_frame) AS frame,
  (SELECT elapsed_s FROM raw_samples r WHERE r.session_id=s.session_id
     AND r.ts_ms<=s.ts_ms ORDER BY r.ts_ms DESC LIMIT 1) AS elapsed_s,
  round(((SELECT max(ts_ms) FROM raw_samples r
     WHERE r.session_id=s.session_id)-s.ts_ms)/1000.0,1) AS tail_s
FROM status_events s WHERE s.event_code=2 ORDER BY s.id DESC LIMIT 20;"
```

A daemon-issued stop has `resolved=stop` or `auto-paused idle belt` in
`~/Library/Logs/treadmill-bluetooth-macos/daemon.log` within ~1 s before it.

- **Stops at 5400 again** → treat the timer as confirmed; consider a toast a few
  minutes before the mark.
- **Stops at another value** → the timer hypothesis is wrong; look at hardware
  (overheating, safety cut-off, power).

Until then: `elapsed_s` restarts from 0 after a stop, so a `stop`/`start` before
the 90-minute mark should avoid the limit if it exists.

## Raw data

**`status_events` rows are deleted after 90 days** (`STATUS_EVENTS_RETENTION`,
`src/store/schema.rs`): session 170 goes around 2027-01-20, session 228 around
2027-03-28. The frames quoted above are the durable copy. `raw_samples` is not pruned.

- `raw_samples` / `status_events`: session 228 (stop event id 2143), session 170.
- JSONL: `workouts/workout-20261228T032748Z.jsonl` in the application data folder.

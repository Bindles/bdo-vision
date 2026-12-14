# 10 · Local bridge and security contracts

## API shape

The bridge binds loopback and serves the paired planner. Port 7288 is the familiar local address but is not a universal guarantee. Inspect `/health` and the current profile's runtime status to identify the instance. The bridge is a local integration service, not a ready-made public backend. Do not expose it to a LAN or put it behind a public tunnel without a separate authentication design.

`vision bridge --tool-reader` also owns the profile capture lock for the life
of the process, so it cannot run beside the Python capture app. The lock is
taken before the loopback listener starts: a request cannot win the profile in
the gap between binding and the producer starting. Its own P3 write routes
recognize that process ownership and do not try to acquire the same lock a
second time. A second process still receives the normal busy/503 answer.
Without `--tool-reader`, the bridge takes no capture lock and keeps the earlier
read-mostly behavior. `--tool-background` is an explicit unsafe opt-in; it does
not weaken window identity, visibility or region checks, only the foreground
requirement.

| Method | Route | Purpose |
| --- | --- | --- |
| GET | `/`, `/planner` | Shipped planner HTML |
| GET | `/app` | Compiled read-only control center |
| GET | `/app.css`, `/app.js` | Compiled control-center assets; no external requests |
| GET | `/app-state` | Polled tool/loot/bridge snapshot; no profile path or PID |
| GET | `/health` | App/bridge identity, version, process and synchronization status |
| GET | `/durability` | Backward-compatible craft signal, optional shared loot and snapshots |
| GET | `/stream`, `/stream-state` | OBS page and its independently opt-in shared snapshot |
| GET | `/cp-reading` | Last bounded CP request/result; never an image |
| GET | `/tool-reader` | Bounded tool status; no debug screenshots |
| GET | `/guild-quest` | Last-seen quest status; no projected credit |
| GET | `/prices` | Cached price-book summary |
| GET | `/timer-earnings` | Scoped earnings; requires optional sharing and matching history identity |
| GET | `/grind-session` | Shared grind session detail |
| GET | `/big-drops` | Read-only accepted-drop journal; requires optional sharing |
| GET | `/gear/extras`, `/gear/builds`, `/gear/sweep` | Extra equipment identities, backups and job polling |
| POST | `/ack` | Acknowledge a valid signal for the current instance |
| POST | `/show` | Request native window restoration for the current instance |
| POST | `/market-prices`, `/craft-quotes` | Import validated quotes or fetch recipe quotes |
| POST | `/grind-command` | Queue a bounded start/pause/finish request |
| POST | `/cp-read` | Queue one explicit CP snapshot; two-pass agreement or an explicit rejection |
| POST | `/gear/ocr`, `/gear/sweep`, `/gear/builds` | On-demand equipment recognition, bounded sweep jobs and validated build backup |

The exact request validation and response fields are in [planner_bridge.py](../../desktop/planner_bridge.py); the native rewrite's route registry is `engine/crates/vision-bridge/src/routes.rs` and its live workers are in `engine/crates/vision-bridge/src/live.rs` plus `engine/crates/vision-readers/`. The generated contracts page lists literal route names extracted from the current source. The table is a navigation guide, not a promise that every route accepts arbitrary JSON.

## Request validation

POST handlers require an allowed origin and JSON content type. Bodies have route-specific byte limits: equipment images have a larger bound than acknowledgments. Ambiguous content lengths, transfer encoding, unexpected content encoding, non-finite JSON numbers and non-object JSON are rejected. Preserve all these checks when adding a route.

Instance IDs protect synchronization against confusing two running sessions; they are not user account authentication. `/health` publishes a stable profile fingerprint, not an absolute profile path; same-profile restoration compares that fingerprint with `runtime-status.json`. Acknowledgments must reference a known positive signal. Grind actions are limited to known commands and a bounded queue. Gear jobs use a nonblocking gate and return busy status rather than spawning unlimited readers. A CP request gets the same gate and a 15-second cooldown; a missed or covered HUD is rejected without values, never carried forward as a current reading.

`/app-state` is a display-only projection, not a second API. It carries the
same filtered tool status, bridge identity and at most twelve recent loot rows
from a read-only SQLite connection. It omits the profile path, PID and
raw database errors; a closed or unreadable ledger is reported as unavailable
instead of creating or migrating a database. The dashboard polls it once a
second, sends no credentials and makes no external requests. The ledger read is
cached for two seconds, so a capture write appears within that window without
opening SQLite on every poll. `vision app` opens
the page only after the loopback listener is ready.

`vision desktop` uses the same bridge start path and the same capture-owning
reader. Its tray, HUD and settings window are local UI state only: the HUD reads
a filtered snapshot through `vision-ui::Host` and has no profile, database,
capture or OCR handle. Settings are held in a separate bounded JSON file
(`shell-settings.json` by default) and contain only HUD visibility, hotkey
enablement and opacity. The HUD displays counts only for a producer row marked
active; paused or stale rows remain historical. A browser `POST /show` is
consumed by the native host and opens the loopback dashboard; it cannot make
the shell capture or read a profile. No path, PID, capture, loot row or
credential is exposed to the shell through the bridge. Quit, Ctrl+C and the
diagnostic `--run-for-ms` all stop the reader first, then shut down the
listener and release the capture lock.

## Concurrency and responses

Copy shared state under the bridge lock. Do not return a mutable internal object that a later update can change while it is being serialized. HTTP handlers cannot directly mutate Tk widgets or use the UI-owned SQLite connection. Queue a request and let the main controller apply it safely.

Use meaningful errors: invalid input is different from an unavailable recognizer, stale history, disabled sharing or a busy job. The browser should preserve its last valid data and explain the condition instead of replacing it with a misleading zero.

## Security maintenance checklist

Use fixed command argument lists for OCR; never pass recognized text into a shell. Bound decoded image dimensions as well as request bytes. Treat all market/OCR strings as text in the browser. Keep private captures and profile paths out of public artifacts. Test foreign origins, oversized bodies, malformed JSON, stale signals and malicious display strings. See [the security tests](../../tests/test_bridge_security.py) and [rendering tests](../../scripts/test_planner_security.js).

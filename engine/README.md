# vision engine — P1/P2/P3/P4/P5/P7 preview (not yet the shipped app)

The build-ready target and release gates for the full Rust 2.0 desktop are in
[the 2.0 specification](../docs/V2-SPEC.md). It is authoritative for RC1 scope
and gates; this README records what the preview measured.

The Rust reader for BDO Vision. It opens the **existing profile in place** and
writes the same `loot` schema as the Python app. The Python app remains the
production reader until the P1 acceptance gate passes; `vision desktop` now has
an optional native loot producer, plus a tray/HUD/planner preview, but not the
native planner cutover.

## Status

| Crate | State |
| --- | --- |
| `vision-core` | Event type, quantity grammar |
| `vision-catalog` | Exact resolver plus margin-gated fuzzy; 217 bundled names or the profile's generated catalog |
| `vision-evidence` | Text-feed content alignment, popup snapshots, slot-keyed tier-2 holds |
| `vision-receipt` | Full chat receipts + item-log rows; `x5`, `x 5`, `×3`, wraps, tags |
| `vision-ocr` | RGB normalization + CTC decode; PP-OCRv6 recognizer; bounded Windows.Media.Ocr second reader |
| `vision-frame` | Row fingerprints + LRU cache so unchanged and scrolled rows skip OCR |
| `vision-pipeline` | Feed frame → OCR → receipts → exactly-once events; dirty rows batched (max three per call); chat, item-log or rare-log |
| `vision-store` | Shipped `loot` schema, profile lock, verified SQLite backups, CSV export |
| `vision-capture` | Windows.Graphics.Capture on a verified HWND, saved UI layout, ink bands, black-frame rejection |
| `vision-cli` | `doctor`, `capture`, `record`, `label`, `replay`, `bench`, `bridge`, `app`, `desktop`, `planner`, `backup`, `export`, `selftest` |
| `vision-bridge` | P2 transport plus P3/P5 routes and the compiled control center: `/durability` + `/health`, `/app`, CSP, security tests, local price/activity/craft/Workerman/gear contracts, the OBS stream page, the grind command queue and one-shot CP/equipment readers |
| `vision-planners` | P3 domain: price-book cache, loot valuation, timer/grind sessions, craft models and panel replies, CP/target plan, Workerman jobs, gear backups; P7 rules for Home snapshot, Big Drops, Fairy Codex, Imperial and browser-state import |
| `vision-readers` | P5 explicit readers: bounded two-pass CP HUD OCR, equipment catalog/title parsing, Tesseract child processes and the user-started tooltip sweep; a miss returns no values |
| `vision-ui` | Native P4/P7 shell preview: Win32 tray, click-through status HUD, configurable global hotkeys, settings window, bounded settings file and the shared planner host with Home, Big Drops, CP, Imperial, Market, Fairy, Gear and Workerman views |

## Commands

Build the release binary and check the machine:

```bash
cd engine
cargo build --release -p vision-cli
./target/release/vision.exe doctor
./target/release/vision.exe doctor --json --check   # exit 1 when not ready
```

Start the local app preview:

```bash
# Serves /app, starts the verified tool reader when models exist, and opens it.
./target/release/vision.exe app --planner ../bdo-market-intelligence.html

# Dashboard only, or print the URL without opening a browser:
./target/release/vision.exe app --planner ../bdo-market-intelligence.html \
  --no-tool-reader --no-open
```

Start the native shell (tray, HUD, hotkeys and settings) instead of the browser
control center:

```bash
./target/release/vision.exe desktop --planner ../bdo-market-intelligence.html

# Read loot in the app (the app owns the profile lock):
./target/release/vision.exe desktop --loot-reader --feed chat

# Dashboard/HUD smoke without creating a tray icon:
./target/release/vision.exe desktop --no-tray --no-hud --run-for-ms 500
```

Open the native planner preview. Its first and default view is the read-only Home
snapshot with accepted totals, saved daily goal, milestones, recent sessions and
persisted reader health; Big Drops is a read-only journal with measured heat and a
personal-rarity shelf; CP Intelligence reads the
imported planner state and has local target and byproduct inputs; Imperial ranks
buy and craft boxes from exact cached item IDs with Guru-only, stock and delivery
totals; Market shows region-scoped cached rows with explicit unknown-price
states:

```bash
# Use a disposable or existing profile; the planner never writes it.
./target/release/vision.exe planner --profile build/my-dev-profile

# Window smoke with a bounded lifetime:
./target/release/vision.exe planner --run-for-ms 1000
```

`desktop` starts the same bridge and verified tool reader as `app`, then owns
the native message loop. With `--loot-reader` it starts the native loot producer
instead of the tool reader, takes the profile lock before the bridge listens, and
starts capture immediately; the tray and settings window expose **Start**,
**Pause** and **Stop**. `--feed` selects `chat`, `item-log` or `rare-log`, and
`--no-tier2` disables the Windows OCR second reader. The tray menu opens the
dashboard, planner, settings and Exit; hotkeys are **Ctrl+Alt+H** (HUD), **Ctrl+Alt+S** (settings),
**Ctrl+Alt+B** (dashboard) and **Ctrl+Alt+Q** (quit). Settings are stored at
`<profile>/shell-settings.json` unless `--settings FILE` is supplied. The HUD
is click-through and shows only an explicitly active bridge/tool snapshot; a
missed read replaces the counts with its stage and reason, so old durability
never looks current. The settings window supports Tab traversal, rebuilds its
tray icon after an Explorer restart, and a browser `POST /show` opens the
dashboard through the native host. A missed read still never advances
`/durability`.

`vision app` is the shortest working path through the Rust rewrite today. It
starts the same loopback bridge as `vision bridge`, defaults the tool reader on
when a model set can be found, and opens the compiled control center. The page
polls `/app-state` once a second for the verified tool row, recent local loot
and bridge identity; it is read-only, uses no external assets and stores no
browser state. If no model set exists it starts the dashboard and P3 routes
without a live reader instead of failing the whole app. The legacy planner is still served at `/planner`; the native planner views are `vision planner` (Home, Big Drops, CP Intelligence, Imperial, Market, Fairy, Gear Studio and Workerman), while the remaining planner views and the P6 cutover stay open. Home is the first and default view: a read-only snapshot of accepted totals, the saved daily goal, derived milestones, up to five recent sessions, persisted reader settings and saved activity from the profile ledger and `settings.json`. Missing files, schemas or settings stay explicit, and Home creates no reward table, file or ledger write. Imperial reads exact cached item IDs and the imported CP, ranks buy and craft boxes for both craft types, applies the Guru-only filter, and separates potential daily profit from unrecorded actual deliveries. Unknown stock and price stay unknown. Market reads NA/EU cached rows without changing the saved region; an item without a quote stays UNKNOWN, and Reload re-reads only the local cache, not a provider. Big Drops reads accepted loot plus the saved insight sessions and grind spots read-only: it shows heat, the prior same-spot sample, and owned trophies with a personal observed hours-per-event pace. A missing session schema shows **TROPHY SECURED**, never an invented rate. CP Intelligence lets the user edit the imported target and byproduct counts in memory; the table shows the single-product NEED, whole BUNDLES, SHORT / LEFT and owned complete-batch VALUE, updates them live, and is not saved. A CP progress line and bar show the exact position and bundle cost. The selected row has ROUTE, STOCK and PAYBACK panels for the single-product exchange and stock split. A fourth MIXED PLAN panel spends owned whole batches from the lowest priced cash value per 900 EXP first, uses catalog order without a complete price set, and shows the target mix opportunity cost. PAYBACK reports that cost; break-even stays unknown until an income plan exists. The CP view reads the cached market quote tables read-only from the profile ledger when it exists, creates no ledger, and never invents a missing price. `vision import-state` saves the browser's combined planner export as a bounded, read-only-friendly `planner-state.json`; the CP view consumes that file plus the local quote cache.
If the legacy planner is absent, `vision app` still serves `/app` and the P3
routes; the planner button is disabled instead of making the app unlaunchable.

Read the live feed into the real profile:

```bash
# BDO must be borderless/windowed and visible; this never sends input.
./target/release/vision.exe capture --feed item-log --seconds 120

# Chat receipts, a known panel rectangle, and no profile write:
./target/release/vision.exe capture --feed chat --region 0,0,560,360 \
  --seconds 30 --dry-run --verbose

# Saved UI layout (the default) removes the need for --region.
```

`--record` can be combined with `--allow-nonempty`; without it, capture waits
for two empty panels exactly like `vision record`. `--feed` is `item-log`
(default), `rare-log` or `chat`. `--bands ink` (default)
finds text lines by their ink; `--bands equal --rows N` cuts equal rows. Chat's
first frame is a baseline; the two log panels count the rows already visible
when capture starts, exactly as Python's `PopupSnapshots(record_initial=True)`
does. A drop is written once, with the capture timestamp. An empty log panel
clears the popup baseline; an unreadable panel does not.

Record a corpus without OCR, and replay it later:

```bash
./target/release/vision.exe record --feed chat --seconds 60 \
  --out "$USERPROFILE/.bdo-vision/recordings/my-session"

./target/release/vision.exe replay \
  --frames "$USERPROFILE/.bdo-vision/recordings/my-session/frames" \
  --rows 4 --feed chat --bands ink \
  --model spike/models/paddle_rec.onnx --dict spike/models/dict.txt \
  --catalog "$USERPROFILE/.bdo-vision/item-catalog.sqlite3" \
  --db "$USERPROFILE/.bdo-vision/loot-history.sqlite3"
```

`record` waits for **two consecutive verified-empty loot panels** before it
starts, so a recording never begins mid-popup. It saves the confirming empty
frame as the reviewed baseline (`[]`), then only changed crops (at most one per
`--interval-ms`) plus `recording.json` and `labels.json`. `--allow-nonempty`
skips the wait when the panel is already occupied and the baseline is known.
In `labels.json`, `null` means unreviewed and `[]` means reviewed with no new
events. The same verified-empty gate applies to `capture --record`; pass
`--allow-nonempty` only when the panel is already occupied and the baseline is
known. `replay` also accepts a folder of PNGs. It takes the profile lock and
makes a verified backup before appending.

Review the recording without a GUI, then score it:

```bash
./target/release/vision.exe label --recording path/to/session --list
./target/release/vision.exe label --recording path/to/session --frame 2 \
  --events "Black Stone x7; Cron Stone x3; Milk x12; Aloe x2"
./target/release/vision.exe label --recording path/to/session --frame 3 \
  --events "Black Pearl x5"

./target/release/vision.exe replay --frames path/to/session/frames \
  --rows 4 --feed item-log --bands ink \
  --model spike/models/paddle_rec.onnx --dict spike/models/dict.txt \
  --labels path/to/session/labels.json
```

Semantics are `;`-separated because item names may contain commas. `--empty`
marks a reviewed frame with no new events, `--clear` puts it back to `null`, and
`--gate` makes `replay` exit 1 unless the corpus has **300+ labelled events,
zero false accepts and ≥99.7 % accuracy**. Matching tolerates a two-frame lag,
because a frame may be captured just before its event is counted. The gate is
**read-only**: it refuses `--db`, checks that the labels belong to the same feed,
and skips black/flat frames instead of letting them clear the baseline. A
five-event recording proves the loop, not the gate.

`replay` prints p50/p95/p99 frame latency, abstentions (a receipt the catalog
could not identify), black frames and peak private memory. `--json` prints one
report object instead of per-event prose, so a scheduled run can archive it:

```bash
./target/release/vision.exe replay --frames path/to/session/frames \
  --model spike/models/paddle_rec.onnx --dict spike/models/dict.txt \
  --labels path/to/session/labels.json --gate --json > gate-report.json
```

Measure the reader, without a game or a profile:

```bash
./target/release/vision.exe bench --frames path/to/session/frames \
  --model spike/models/paddle_rec.onnx --dict spike/models/dict.txt \
  --runtime spike/models/onnxruntime.dll --rows 6 --batch 3 --runs 20
```

`bench` reports model load, one row, a batch, a cold frame, a still frame, a
frame with one changed row, the resize cost of the frame, and memory
before/after the first inference. It also proves that a batch decodes exactly
the same text as one call per row, in order; a mismatch fails the command. This
is a cost measurement, not an accuracy claim. `--batch` is capped at the shipped
limit of three. `--uncapped` is a research override for reproducing the measured
memory cliff (batch 4 ~180 MB, batch 8 ~313 MB); it is never used by capture or
replay. `--no-arena` measures the ONNX runtime trade-off. `--text` adds each
row's decoded text for a model-parity diff; with `--json` it becomes a
`row_text` array, so the report stays one object.

Measured on 8 Dec 2026 (release, median of three 10-run passes on
`spike/chat-frames`: 480×288, six bands, 20-thread host):

| Path | Measured |
| --- | ---: |
| One row | **5.9 ms** (was 6.5) |
| Batch of three, per row | **5.3 ms** |
| Cold six-row frame | **31.6 ms** (was 35.5) |
| One changed row | **6.4 ms** |
| Still frame | **0.09 ms** |
| `replay`, four frames, mean | **11.9 ms** (was 14.4) |
| Peak private, model loaded | **114 MB** |

The remaining cost is the recognizer: P0 measured the ONNX graph alone at
5.3–5.7 ms per row, so the 5.9 ms row adds only preprocessing and decode. A 6×
row speedup needs a different model, not different Rust. Dynamic int8
quantization shrank the model from 20.2 MB to 5.4 MB, but changed `x` to `×`,
dropped one separator, and failed the batch/single equality guard. It is not
shipped and no accuracy claim is made for it. The release binary is 6.33 MB
with `opt-level = 3`; the `z` build was 3.15 MB.

Host load moves these numbers: the same binary measured 7.3 ms per row and an
81 ms cold frame at 53 % CPU load. Compare runs taken under similar load.

### Still-frame pass (9 Dec 2026)

The still path now returns from a whole-scan memo before any row is parsed or
resolved. Equal rows are fingerprinted in place instead of being copied into one
image per row, ink bands are reused while the panel pixels are unchanged, parsed
rows and catalog results are memoised, and the CTC argmax reduces four classes
per SSE-width block instead of making two full passes over 18,710 logits.

| Path (same host, same chat fixture) | Before | After |
| --- | ---: | ---: |
| Still frame, `vision bench` | 0.091 ms | **0.013 ms** (7.0x) |
| Still frame, `vision replay` (split included) | 0.39 ms | **0.02 ms** (≈19x) |
| Still frame, `--bands ink` | 0.48–0.50 ms | **0.02–0.03 ms** (≈20x) |
| One row / batch / cold frame | — | within ~10 % (model-bound) |

Decoded text, OCR passes and events were identical on the four-frame fixture,
and the gated real-Tesseract CP test still reads 490 CP / 88.0 %. The remaining
row cost is the ONNX graph: 5.6–6.1 ms of a 6.1 ms single-row call. Batch 4
measures 5.84 ms/row but peaks at 180 MB, so the shipped cap stays three. The
memo replays the tracker with the cached slots, so ambiguity and exactly-once
behaviour are unchanged; it is not a "skip if nothing happened" shortcut.

The reader paths got the same treatment: the two CP HUD passes and the two
focused gear crops now run side by side, and a 12-frame tooltip sweep recognizes
up to four frames at once, bounded by core count. On a synthetic 356×70 CP strip, two Tesseract children
measured **0.269 s serial → 0.160 s parallel** (median of three, −40 %). Inputs,
pass order, agreement and merge rules are unchanged. A gated real-Tesseract test
reads the fixture strip as 490 CP / 88.0 % on both passes. No live-BDO
end-to-end timing exists yet.

`--no-arena` (also `--low-memory` on `bridge`, `app` and `desktop`) drops the
ONNX CPU arena. Steady private memory falls from **112 MB to 45 MB (−60 %)** and
steady working set from 118 MB to 66 MB (−44 %), at **8.2 ms per row (+39 %)**
in the quiet pass (up to +56 % on a loaded host, where every path slows). Peak
private falls only 24 % (114 → 86 MB): the first inference allocates its
workspace before it can release it. The fast path stays the default.

Serve the legacy planner and compatibility API on loopback:

```bash
./target/release/vision.exe bridge \
  --planner ../bdo-market-intelligence.html --port 0
# bridge: http://127.0.0.1:<port>
# bridge: profile <20-hex fingerprint>
```

`--port 0` asks the OS for an ephemeral port; without it, the shipped
7283–7292 search order is used. `--current`, `--maximum` and `--seconds` set
the initial craft reading; `--profile` selects both the fingerprint source and
the P3 data root (`loot-history.sqlite3`, gear backup and Workerman cache). The
bridge binds only `127.0.0.1`, opens the history database only for a registered
domain route, and never serves a path supplied by a request. Ctrl+C stops it.

Start the live P5 durability producer in the same process:

```bash
./target/release/vision.exe bridge \
  --planner ../bdo-market-intelligence.html --port 0 \
  --tool-reader --models spike/models
# tool reader:  two-frame confirmation 1.5s · scan interval 10.0s
# tool reader:  verified Alchemy Tool 2491/3000 · signal 1 · use confirmed
```

Without `--tool-reader` the command is the P2 transport plus the P3 **local
domain** preview: `Bridge::publish_reading`, the status setters,
`update_crafting_loot`/`clear_crafting_loot` and `take_show_request` are the API
a future Rust app calls, and `/durability` stays at its initial values. With
`--tool-reader`, the bridge owns the verified visible BDO window, reads cooking
and alchemy labels with the same PP-OCRv6 assets as `capture`, and publishes
only a two-frame verified reading through the existing `publish_reading` API.
The legacy payload is unchanged (`source: "ocr"`, capture-time `observed_at`,
`bridge_version: 12` on a send, optional loot/quest fields omitted rather than
invented). Python remains the production reader and the owner of network
refreshes until P6.

Tool-reader options:

| Option | Meaning |
| --- | --- |
| `--tool-region x,y,w,h` | Read one client-relative label region. Without it the whole verified client is searched. |
| `--tool-interval-ms N` | Scan interval, 2000–120000 (default 10000). |
| `--tool-confirm-ms N` | Gap between the two captured frames, 1250–3000 (default 1500). |
| `--tool-background` | Explicitly allow a non-foreground BDO window. A covered window is not safe to read. |
| `--low-memory` | Drop the ONNX CPU arena. Steady memory is about 60 % lower and a recognised row is about 39 % slower (up to 56 % under load). |
| `--models DIR` | Folder with `paddle_rec.onnx`, `dict.txt`, `onnxruntime.dll`. |

The bridge takes the profile's single-instance lock before it starts listening,
so Python and the engine cannot both own capture and an early domain request
cannot take the profile first. It only publishes when two independently captured
frames agree on one tool title and capacity with a plausible non-increasing
value. A static full-scene counter is reported as `found`, not published,
because position alone does not prove which tool is active; an explicit
`--tool-region` may publish a static verified value. Every miss, blank frame,
ambiguous multi-tool scene, unreadable label or closed window updates
`/tool-reader` with `unreadable`/`absent`/`ambiguous`/`paused`/`waiting` and
leaves the last `/durability` reading and `signal` untouched.

### Bridge route status

| Served from Rust | Notes |
| --- | --- |
| `GET /`, `/planner` | The shipped planner HTML, same origin |
| `GET /app`, `/app.css`, `/app.js` | Compiled, read-only control center; no external assets |
| `GET /app-state` | Polled tool/loot/bridge snapshot; no profile path or PID |
| `GET /fairy` | `fairycodex.html` beside the planner |
| `GET /health` | identity, signal/ack, port, planner presence, profile fingerprint; no path |
| `GET /durability` | legacy shape, companion/guild snapshots, `loot_revision` slimming |
| `GET /cp-reading`, `/cp-plan`, `/guild-quest` | state snapshots; no producer in the standalone command |
| `GET /tool-reader` | bounded tool status; live when started with `--tool-reader` |
| `GET /stream` | The OBS page, with `desktop/assets/stream-overlay.js` embedded; it polls `/stream-state` |
| `GET /stream-state` | 403 on a bare `Bridge`; the native app publishes its local snapshot |
| `GET /craft-panel-events` | SSE transport with newest-stream takeover |
| `POST /craft-panel-result` | request/instance identity, bounded result, recipe-panel validation |
| `POST /ack`, `/show` | instance/signal checks; show request is consumable once |
| `OPTIONS *`, `GET /favicon.ico` | preflight and empty icon |
| `GET /prices`, `POST /market-prices` | local quote snapshot and validated market writes |
| `GET /timer-earnings`, `GET /grind-session` | silver valuation and retained grind detail from the profile |
| `GET /big-drops` | read-only full accepted-drop journal; sharing-gated; missing ledger or broken quote cache is unavailable, not zero |
| `POST /craft-model`, `/craft-quotes`, `/craft-market` | model validation; quote routes read cached provider details or bridge-written base quotes, with explicit missing IDs |
| `POST /workerman` | cached reference jobs, CP calculation and discrete payback |
| `GET /gear/extras`, `/gear/builds`, `POST /gear/builds` | exact catalog supplement and atomic backup save/load |
| `POST /grind-command` | current instance, optional sharing, `start|pause|finish`, bounded spot/target/goal and a five-command queue |
| `POST /cp-read`, `GET /cp-reading` | one queued CP snapshot with a 15-second cooldown; the worker publishes `waiting`, then `accepted` only when two passes agree, otherwise `rejected` with no values |
| `POST /gear/ocr` | bounded data-URI image + validated catalog; returns candidates only after OCR, or an explicit 400/503 |
| `GET /gear/sweep`, `POST /gear/sweep` | current job polling and a bounded, user-started tooltip sweep; the job never fabricates a candidate |

`/craft-quotes` and `/craft-market` never fetch from a provider. They read
cached provider details or the base quotes the bridge itself wrote through
`/market-prices`; a cache miss answers `503` `Market lookup unavailable;
cached values retained`. `/craft-market` also reports `complete` and `missing`
so a partial cache is not mistaken for the full craft set. Cached detail rows
must match the bundled item name and keep their original timestamp. That is
the same answer an offline Python bridge gives, and it never substitutes a
zero or a guessed price. Read routes open SQLite read-only and never create
tables. Network refreshes
remain Python-only; `vision_planners::workerman::normalize` ports the
reference transformation for a later refresh step. Domain writes take the
profile lock, so they refuse to race the Python app that owns capture.

All 37 registry routes are served natively; there is no Python-only
dependency table or 501 fallback left. The live reader contract is deliberately
narrow. `/stream` serves the page; the native app publishes a local
no-run/live `stream` snapshot while it runs, so `/stream-state` is live outside
tests. `/grind-command` is consumed by the same native session owner, which
publishes an empty-loot `crafting_loot` snapshot and tracks start, pause and
finish. The native session is a timer only: it does not capture loot, so its
values stay zero and it never invents drops.
`/cp-read` queues one request and returns immediately; a single background
worker waits three seconds for the user to bring BDO forward, captures only the
small default HUD strip, runs two OCR passes and publishes values only on exact
agreement. A missing window, a covered/moved client, a busy reader or ambiguous
text publishes `rejected` with no `cp`/`percent`/`unused` fields. The CP request
keeps the Python 15-second cooldown and five-command bound.

`/gear/ocr` validates the full catalog and image bounds before spending CPU and
returns candidates with `review_required: true`; it never applies them. The
sweep samples at most twelve bounded tooltip crops after an explicit request and
returns a job that can end in `review`, `cancelled` or `error`. Lite Use rejects
new CP/equipment OCR and cancels an in-flight sweep. The filtered snapshots
(`/cp-plan`, `/guild-quest`) remain transport views; `/tool-reader` has a real
producer when `bridge --tool-reader` is active. A missed tool scan reports an
explicit unknown stage; the last verified value is retained in the stale row
and the legacy reading is not replaced.

Every response, including errors and SSE, carries `Cache-Control: no-store`,
`X-Content-Type-Options: nosniff`, `X-Frame-Options: DENY`,
`Referrer-Policy: no-referrer`, CORP/COOP `same-origin`,
`X-Permitted-Cross-Domain-Policies: none`, `X-XSS-Protection: 0`, a restrictive
`Permissions-Policy`, and
`Content-Security-Policy: frame-ancestors 'none'; object-src 'none'; base-uri 'none'`.
The paired `Origin` is echoed only when it is exactly the bridge's
`http://127.0.0.1:PORT` or `http://localhost:PORT`, with `Vary: Origin` and
`Access-Control-Allow-Private-Network: true`. Foreign/opaque origins, a rewritten
`Host`, duplicate `Host`/`Origin`, and `Sec-Fetch-Site: cross-site` are refused.
Framing is deliberately stricter than Python: `Transfer-Encoding`, duplicate
`Content-Length`, `Content-Encoding` and non-JSON POST bodies are refused before
route dispatch, while Python rejects some of these only while reading a POST.
The P2 payload uses the legacy `bridge_version` rules: initial `/durability` and
`/health` report 13, while the first `send` payload reports 12 as Python does.

Back up or export the ledger:

```bash
./target/release/vision.exe backup
./target/release/vision.exe export --out loot.csv
```

`backup` uses SQLite's backup API and verifies the copy. `export` opens the
ledger read-only, so an older Python profile is never migrated just to write a
CSV.

### Models and catalog

`capture`, `record` and `bridge --tool-reader` look for `paddle_rec.onnx`,
`dict.txt` and `onnxruntime.dll` in the profile, beside the executable, or in
`spike/models`.
Override with `--models DIR` (or `--model`, `--dict`, `--runtime`). The catalog
comes from the profile's generated `item-catalog.sqlite3`; `--catalog` accepts
that file or a JSON array of names. Without either, 217 public names are used and
the command says so. The model, dictionary and runtime are pinned local assets;
nothing is downloaded at build or run time.

## What was verified

On this machine, 6–15 Dec 2026:

- `cargo test --workspace`: **513 passed, 0 failed, 8 ignored** (the real-model,
  Windows OCR and desktop-window tests need local assets or a desktop session),
  including the P3 Python
  golden replay (`vision-planners/tests/parity.rs`) and 35 `vision-tools`
  parser/verifier tests. The native shell adds 19 `vision-ui` settings/HUD/hotkey tests,
  three `desktop` host tests (one opens and closes the native settings window;
  one drives the first HUD hotkey) and four `lifecycle` process tests for the
  profile lock and listener release. The
  real-model regressions are separate and ignored by
  default because their assets are gitignored: `cargo test -p vision-cli --test
  model_batch -- --ignored`, `cargo test -p vision-cli tool_reader --
  --ignored`, `cargo test -p vision-ocr windows_ocr::tests -- --ignored` and
  `cargo test -p vision-cli --test desktop_loot -- --ignored`. `cargo clippy
  --workspace --all-targets`: no warnings. `python
  dev.py doctor` passes; the Python regression suite is a separate gate and is
  not claimed by this engine commit.
- WGC on a painted test window matched the painted pixels exactly; copying a
  240×160 frame took **0.90 ms**. Five consecutive `live-ocr-probe` runs read a
  four-row baseline and a one-row scroll as **exactly one event**.
- The real `vision capture` command, against a test window named
  `BlackDesert64.exe`, read `Black Stone | Cron Stone | Milk | Aloe`, then a
  scroll, and wrote exactly one `Black Pearl x5` to a **disposable profile**.
  The real 19,025-row profile was unchanged (same row count and mtime).
- The default **item-log** path was exercised end-to-end: four bare rows were
  counted once when capture started, the scroll added exactly one
  `Black Pearl x5`, and the disposable ledger held five rows in order. With
  `--json`, all six stdout lines (five events and the summary) parsed as JSON.
- `vision record` and `capture --record` both refused a recording until two
  empty panels appeared; each wrote a blank baseline and marked only that frame
  `[]`. After `vision label` reviewed the changed frames, `vision replay
  --labels` scored **5/5 correct, 0 missed, 0 extra** in 54.4 ms; `--gate`
  correctly exited 1 because the corpus has only five events. A gate run with
  `--db` was rejected before it could write, and a matching ledger stayed at
  five rows. A second replay made a verified backup of the one-row ledger
  before appending.
- Per-row recognition is 5.3–5.7 ms p50 in `spike/`. In the live four-row run,
  the cold baseline took 43 ms and the one-new-row frame took 12 ms.
- `vision bench`, six bands at 48×480 through the shipped pipeline (20
  repetitions on a 20-thread desktop): **single row 7.1 ms p50**, **batch of
  three 6.2 ms/row** (identical text to single calls), **cold frame 37.7 ms p50 /
  38.3 ms p95**, **still frame 0.10 ms**, **one changed row 7.0 ms**. Across
  runs under varying host load, single row was 6.9–9.2 ms and the cold p95
  38–51 ms; one heavily loaded run measured 27 ms/row and a 382 ms p95. These are
  observed ranges on a shared desktop, not a guarantee. A still frame on the
  chat fixture costs 0.07–0.11 ms; a composite of six resolved rows measured
  0.61 ms, so that figure depends on how much receipt/catalog work is visible.
- Private memory: **43 MB with the model loaded**, **77 MB after a single row**,
  and **113 MB peak with the three-row batch** — inside the ≤120 MB target with
  the working set at 117 MB. The batch size is capped at three because the
  ONNX Runtime workspace steps up sharply: batch 4 peaks near 180 MB (about
  1.6×) and batch 8 near 313 MB, while the per-row gain flattens. Six- and
  twelve-row frames both stayed at 113 MB. Reproduce with `bench --uncapped`. Disabling memory patterns did not lower private memory and
  measured slower in an uncontrolled same-day comparison, so the default stays.
- `vision replay` reports the same latency percentiles, abstentions, black
  frames and peak private memory, and `--json` emits one report object.
- The bridge suite runs real loopback sockets: **38 HTTP regressions** port
  the Python origin/Host/CSP, framing, slow-body, worker-limit, ack, static and
  read-only snapshot tests, plus `/durability` revision slimming, SSE takeover,
  the route inventory, the P3 price/activity/craft/Workerman/gear round trip,
  the six live-reader handlers and the capture-owner write regression. It also
  covers the `/app` assets and `/app-state` payload, including the no-path
  check, and the local loot read. A separate CLI test starts `vision
  bridge` and reads `/health`. The release binary was also smoke-tested against
  the real 1.5 MB planner: `/planner` returned it with the security headers,
  `/health` and `/durability` had the legacy shape, and foreign-origin and
  rebinding requests returned 403/403.
- **P1 loot capture is wired into the native app behind `--loot-reader`.** A
  synthetic window named `BlackDesert64.exe` was captured by the real `vision
  desktop` process with WGC, PP-OCRv6, the evidence tracker and SQLite. The
  ignored end-to-end tests wrote chat, item-log and rare-log rows, including
  `Black Pearl x5` exactly once, and refused a second `vision capture` on the
  same profile with **already running**. They replayed every existing synthetic
  frame fixture through `vision replay` with per-fixture feeds and expected
  events. A separate ignored Windows OCR smoke test read a real row through
  Windows.Media.Ocr.
- **P5 tool durability is live behind `--tool-reader`.** One synthetic window
  named `BlackDesert64.exe` painted `Alchemy Tool (2,491 / 3,000)` and decreased
  it once a second. The real bridge command captured it with WGC, ran PP-OCRv6
  over the detected label lines, verified a two-frame pair and published
  `Alchemy Tool 2469/3000` through `/durability` with `source: "ocr"`,
  `bridge_version: 12` and an advancing `signal`; `/tool-reader` reported
  `tracking`. The optional `crafting_loot` and `guild_quest` keys stayed absent.
  Closing the synthetic window left the last `current`/`signal` unchanged across
  later scans and changed `/tool-reader` to `waiting` with the row marked
  `Last verified · awaiting refresh`. A separate real-model ignored regression
  reads the checked-in synthetic 2491/2490 label frames and verifies the pair.
- P3 parity uses a pinned fixture generated by `engine/tools/p3_golden.py` from
  the production Python modules and a synthetic temporary database. The Rust
test replays the same seed and compares prices, timer earnings (including the
craft filter), retained grind detail, craft model/panel validation, the full
CP report and target plan, the Workerman model and gear validation. No
profile or market cache is read while generating or running it.
- The native Workerman refresh builds the quote index and CP completion plan
  once, uses the compact job summary and skips the bridge payback timeline, and
  builds typed rows without a JSON round-trip. One typed modeled-job builder
  feeds both the compact summary and the full bridge response, so their values
  cannot drift. The CP view caches its catalog products and exchange curve per
  process. Pure tests compare the compact summary with the full bridge model;
  the planner window smoke test still passes on a disposable profile with no
  ledger written.

## What is not verified

- **No live Black Desert client was available.** Window identity, saved-layout
  geometry, foreground/visibility gating and DPI behavior were exercised on a
  synthetic borderless window with the real capture and CLI code, not on BDO.
  Do not claim P1 acceptance from these runs.
- **The 300-drop accuracy corpus is still open**, so accuracy is not claimed.
  `vision record` and `vision label` now produce and review it, and
  `vision replay --labels --gate` scores it; reviewing frames is still manual.
  P1 needs ≥99.7 % exact-event accuracy and 0 false accepts on the holdout.
- **P5 has no live BDO acceptance yet.** The tool producer was exercised end to
  end on a synthetic BDO-named window with the real capture and recognizer code,
  but not on a running Black Desert client. Full-scene label discovery has one
  synthetic layout, not the real UI scales, overlap, camera movement, multiple
  nearby tools or font variations. Do not claim P5 accuracy or live-game
  acceptance from these runs. Python remains the production reader.
- **The native shell is a preview, not the full Command Center.** `vision
  desktop` owns the bridge, the verified tool reader, a Win32 tray, a
  click-through status HUD, global hotkeys and a settings window. It does not
  yet provide the Python app's reveal/craft overlays, live panels, the full set
  of native planners or full tray restoration, and it is not a replacement for the Python
  app. Without `--tool-reader` or `--loot-reader`, the Rust bridge has no capture
  producer and `/durability` stays at its initial values. `--loot-reader` and
  `--tool-reader` cannot share the one window, so choosing both is an error.
  The CP/equipment readers are native, but they still need a real BDO client and
  Tesseract for acceptance; without those they return an explicit
  rejection/error, never a value. The native session controller consumes
  `/grind-command` start, pause and finish; it owns a timer and labels, publishes
  empty shared-loot rows and never claims a captured drop. The native producer
  writes the ledger, which `/app-state` reads. Craft quote routes serve cached details or
  bridge-written base quotes (and mark missing craft IDs); provider refreshes
  remain Python's job. The native planner has eight views (Home, Big Drops, CP,
  Imperial, Market, Fairy, Gear and Workerman); the remaining views and the exclusive
  Python cutover (P6) are not done. The P4 shell is a working preview surface; the full
  overlay/panel scope and the remaining P7 views remain open.
- **The P1 holdout and live-client checks are still open.** Windows OCR tier 2
  is wired: a row the first reader cannot identify is re-read by the bounded
  Windows.Media.Ocr reader, and is accepted only when the same item and
  quantity appear at the same slot on two frames inside 900 ms. Any failed,
  changed or expired read publishes nothing. That path was exercised on a
  synthetic row and unit tests, not on the 300+ labelled drop holdout or a live
  Black Desert client.
- The 113 MB peak and 7 ms row cost are for this pinned model, ONNX Runtime
  build and host. A different export, runtime or CPU must be re-measured; the
  batch-3 cap exists because the same host showed a 313 MB peak at batch 8.

## Rules that live here

- A quantity is only accepted when the whole token is a complete English integer
  (up to 1,000,000). A damaged `x?` or `x1B` never becomes `1`.
- Two observations are the same event when item, quantity, kind and timestamp
  match; whether the `xN` was legible (`quantity_explicit`) is not part of
  identity.
- Unreadable slots are holes. They are retried in place and never become loot.
  Old and new rows are aligned by **content**, not by suffix position, so a
  spurious hole cannot shift a counted row into a new slot and count it twice.
- A frame that is not a bottom scroll (no safe overlap, a top or middle
  insertion, a partial replacement) is reported as ambiguous and never counted.
- One baseline serves slot and flat scans, as in Python. A reader that switches
  representation is compared against the same baseline, never silently reset.
- A **popup** baseline is cleared only by two consecutive visibly empty scans;
  one empty or unreadable scan cannot. The chat feed never clears its baseline
  — a repeated identical notification is not new loot.
- Tier-2 holds are keyed by slot, so one row cannot confirm another; a hold keeps
  the first frame's timestamp, is discarded when the key or quantity changes,
  and expires instead of publishing late.
- One process owns a profile while it writes. The lock conflicts with Python's
  `instance.lock`; a verified backup is taken before the first write. A missed
  read stays unknown; nothing is invented to fill a gap. `bridge --tool-reader`
  and `desktop --loot-reader` hold that capture lock for their lifetime and
  their own P3 writes check that ownership instead of trying to lock the
  profile twice. Start, pause and stop change scheduling only; they never
  release the lock.
- Tool durability exists only as a complete, whole-word tool-labelled
  `current / maximum` in range (100–100,000) read from two captured frames
  1.25–3.0 seconds apart. Grouped thousands need exact three-digit groups and
  ungrouped values cannot have leading zeros. A damaged digit, malformed group,
  missing separator, any damaged counter-like neighbour on the label, an
  unreadable neighbouring label, more than one title on one line, multiple
  distinct counters, a blank frame or an implausible jump produces no reading.
  A full-scene static counter is `found`,
  not published; an explicit region may publish it. Two tools with the same
  capacity but different titles are different sessions. Durability increases
  reset the session and need fresh use.
  Estimates never enter the bridge payload: `/durability` always carries the
  last verified value, and `/tool-reader` says when that value is stale.
- A still frame never resizes, splits or recognises a row: the source pixels are
  fingerprinted in place, a whole-scan memo returns before the parser, and a
  resize happens only for a row that needs OCR. The memo still replays the
tracker with the cached slots, so ambiguity is reported exactly as before.
- Dirty rows are recognised in batches of at most three, but a batch must
  decode exactly what single-row calls decode for the same pixels, in input
  order. `vision bench` fails if it does not. The cap is a measured memory
  limit, not a tuning preference: batch 4 raises peak private memory from
  113 MB to about 180 MB.
- Capture is read-only: no memory reads, no input, no automation. The cursor is
  excluded from the frame. `--background` is an explicit opt-in, and a hidden,
  minimized or non-foreground window is reported instead of silently read.
- Capture, record and replay run at **below-normal process priority**, so OCR
  work cannot compete with the game or the desktop.

## Development

```bash
cargo test --workspace
cargo test -p vision-cli --test model_batch -- --ignored   # needs spike/models
cargo test -p vision-cli tool_reader -- --ignored          # needs spike/models
cargo test -p vision-ocr windows_ocr::tests -- --ignored  # needs spike/models and a Windows OCR language pack
cargo test -p vision-cli --test desktop_loot -- --ignored # needs spike/models and a desktop session
cargo clippy --workspace --all-targets
cargo run --release -p vision-cli -- selftest

# WGC pixel probe and end-to-end synthetic OCR probe (Windows):
cargo run --release -p vision-capture --example capture-probe -- --onscreen
cargo run --release -p vision-capture --example live-ocr-probe -- --models spike/models

# Tool producer: a synthetic window named BlackDesert64.exe paints a decreasing label.
cp target/release/examples/window-stage.exe target/release/BlackDesert64.exe
./target/release/BlackDesert64.exe --tool --hold 45
./target/release/vision.exe bridge --planner ../bdo-market-intelligence.html \
  --port 0 --tool-reader --tool-background --tool-interval-ms 2000 --models spike/models

# PP-OCR spike assets (gitignored):
cd spike && bash fetch-models.sh
```

`cargo test` must pass on any platform: the core, evidence, catalog, receipt,
frame and store crates are platform-free; `vision-pipeline` and `vision-cli`
link ORT; only `vision-capture` links Windows.

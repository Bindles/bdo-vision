# vision engine — P1/P2/P7 preview (not yet the shipped app)

The Rust reader for BDO Vision. It opens the **existing profile in place** and
writes the same `loot` schema as the Python app. The Python app remains the
production reader until the P1 acceptance gate passes; this binary is the
engine and its tools, and it includes a native planner preview, not the
production planner.

## Status

| Crate | State |
| --- | --- |
| `vision-core` | Event type, quantity grammar |
| `vision-catalog` | Exact resolver plus margin-gated fuzzy; 217 bundled names or the profile's generated catalog |
| `vision-evidence` | Text-feed content alignment, popup snapshots, slot-keyed tier-2 holds |
| `vision-receipt` | Full chat receipts + item-log rows; `x5`, `x 5`, `×3`, wraps, tags |
| `vision-ocr` | RGB normalization + CTC decode; PP-OCRv6 recognizer |
| `vision-frame` | Row fingerprints + LRU cache so unchanged and scrolled rows skip OCR |
| `vision-pipeline` | Feed frame → OCR → receipts → exactly-once events; dirty rows batched (max three per call); chat, item-log or rare-log |
| `vision-store` | Shipped `loot` schema, profile lock, verified SQLite backups, CSV export |
| `vision-capture` | Windows.Graphics.Capture on a verified HWND, saved UI layout, ink bands, black-frame rejection |
| `vision-cli` | `doctor`, `capture`, `record`, `label`, `replay`, `bench`, `bridge`, `planner`, `import-state`, `backup`, `export`, `selftest` |
| `vision-bridge` | P2 preview: portable routes, `/durability` + `/health`, CSP and the shipped security tests; Python-only domain routes answer 501 |
| `vision-ui` | P7 native planner host: Win32 window, Big Drops and CP Intelligence views. The P4 tray/HUD/settings code is present but not wired to the CLI in this preview. |
| `vision-planners` | P7 rules: Big Drops/Fairy/Imperial/gear/craft/CP, browser-state import and bounded native state. |

## Commands

Build the release binary and check the machine:

```bash
cd engine
cargo build --release -p vision-cli
./target/release/vision.exe doctor
./target/release/vision.exe doctor --json --check   # exit 1 when not ready
```

Open the native planner preview. Its first view is a read-only Big Drops
journal; the CP Intelligence view reads the imported planner state and has
in-memory target and byproduct inputs:

```bash
# Use a disposable or existing profile; the planner never writes it.
./target/release/vision.exe planner --profile build/my-dev-profile

# Window smoke with a bounded lifetime:
./target/release/vision.exe planner --run-for-ms 1000
```

`vision planner` uses one loader thread for profile reads. Big Drops reads
`loot-history.sqlite3`; CP Intelligence reads `planner-state.json`. A missing
ledger or import is **unavailable**, not zero. CP edits change only the loaded
page: the target accepts 0–600, the counts accept up to 1,000,000,000, and F5
reloads the file. No market price is invented; every value stays **Unpriced**.

`vision import-state` validates a browser `bdo-vision-planner-state.json` export
and writes a bounded, atomic `<profile>/planner-state.json`. It never opens or
creates the ledger. See [the native planner handbook](../docs/handbook/37-native-planner.md).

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
frame with one changed row, and memory before/after the first inference. It also
proves that a batch decodes exactly the same text as one call per row, in order;
a mismatch fails the command. This is a cost measurement, not an accuracy claim.
`--batch` is capped at the shipped limit of three. `--uncapped` is a research
override for reproducing the measured memory cliff (batch 4 ~180 MB, batch 8
~313 MB); it is never used by capture or replay.

Serve the legacy planner and compatibility API on loopback:

```bash
./target/release/vision.exe bridge \
  --planner ../bdo-market-intelligence.html --port 0
# bridge: http://127.0.0.1:<port>
# bridge: profile <20-hex fingerprint>
```

`--port 0` asks the OS for an ephemeral port; without it, the shipped
7283–7292 search order is used. `--current`, `--maximum` and `--seconds` set
the initial craft reading; `--profile` selects the fingerprint source. The
bridge binds only `127.0.0.1`, does not open the profile database or take the
capture lock, and never serves a path supplied by a request. Ctrl+C stops it.

This is the P2 **transport** preview: `Bridge::publish_reading`, the status
setters, `update_crafting_loot`/`clear_crafting_loot` and
`take_show_request` are the API a future Rust app calls. The standalone command
has no capture producer yet, so `/durability` stays at its initial values until
that wiring exists. The missing producer is the P5 tool-durability reader (plus
the native app loop), not a `--bridge` flag on the existing loot capture. Python
remains the production reader.

### Bridge route status

| Served from Rust | Notes |
| --- | --- |
| `GET /`, `/planner` | The shipped planner HTML, same origin |
| `GET /fairy` | `fairycodex.html` beside the planner |
| `GET /health` | identity, signal/ack, port, planner presence, profile fingerprint; no path |
| `GET /durability` | legacy shape, companion/guild snapshots, `loot_revision` slimming |
| `GET /cp-reading`, `/cp-plan`, `/tool-reader`, `/guild-quest` | state snapshots; no producer in the standalone command |
| `GET /stream-state` | 403 until optional OBS sharing is enabled |
| `GET /craft-panel-events` | SSE transport with newest-stream takeover; `POST /craft-panel-result` is still 501 (`craft_panel_contract`) |
| `POST /ack`, `/show` | instance/signal checks; show request is consumable once |
| `OPTIONS *`, `GET /favicon.ico` | preflight and empty icon |

| Still Python-only (`501` + `python_dependency`) | Dependency |
| --- | --- |
| `GET /stream` | `live_grind` |
| `GET /prices`, `POST /market-prices`, `POST /craft-quotes` | `price_book` |
| `POST /craft-market` | `price_book+craft_economy` |
| `POST /craft-model` | `craft_economy` |
| `POST /craft-panel-result` | `craft_panel_contract` |
| `POST /grind-command` | `live_grind` |
| `POST /cp-read` | `cp_ocr` |
| `POST /workerman` | `workerman+cp_planner` |
| `GET /gear/extras` | `gear_catalog` |
| `GET /gear/builds`, `POST /gear/builds` | `gear_store` |
| `GET /gear/sweep`, `POST /gear/sweep` | `gear_sweep` |
| `POST /gear/ocr` | `gear_ocr` |
| `GET /timer-earnings`, `GET /grind-session` | `activity_data+price_book` |

The filtered snapshots (`/cp-reading`, `/cp-plan`, `/tool-reader`,
`/guild-quest`, `/stream-state`) are transport views of state that only the
native app or tests publish in P2; they are not live readers yet.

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

`capture` and `record` look for `paddle_rec.onnx`, `dict.txt` and
`onnxruntime.dll` in the profile, beside the executable, or in `spike/models`.
Override with `--models DIR` (or `--model`, `--dict`, `--runtime`). The catalog
comes from the profile's generated `item-catalog.sqlite3`; `--catalog` accepts
that file or a JSON array of names. Without either, 217 public names are used and
the command says so. The model, dictionary and runtime are pinned local assets;
nothing is downloaded at build or run time.

## What was verified

On this machine, 6–7 Dec 2026:

- `cargo test --workspace`: **177 passed, 0 failed**. The real-model batch
  regression is separate and ignored by default because its assets are
  gitignored: `cargo test -p vision-cli --test model_batch -- --ignored`. `cargo clippy
  --workspace --all-targets`: no warnings. `python dev.py doctor` passes; the
  Python regression suite is a separate gate and is not claimed by this engine
  commit. That run predates the planner crate; the planner tests in this list
  are later and separate.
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
- The P2 bridge suite runs real loopback sockets: **23 HTTP regressions** port
  the Python origin/Host/CSP, framing, slow-body, worker-limit, ack, static and
  read-only snapshot tests, plus `/durability` revision slimming, SSE takeover
  and the explicit 501 table. A separate CLI test starts `vision bridge` and reads
  `/health`. The release binary was also smoke-tested against the real 1.5 MB
  planner: `/planner` returned it with the security headers, `/health` and
  `/durability` had the legacy shape, and foreign-origin, rebinding and
  `python_dependency` requests returned 403/403/501.
- The native planner window tests run against a disposable profile:
  `cargo test -p vision-ui` (44 tests) and the two `vision-cli` planner window
  tests pass. The CP input test starts from the browser example plan with no
  leaf count, clicks the 510 preset, edits target 600, catalyst 99, clears
  witch and sets leaf 20, then presses F5 and checks the imported values
  return. It checks the imported and effective values, the cleared example
  flag, `edited: true`, `unpriced: 3`, and that the profile still holds only
  `planner-state.json`. The input strip itself was not visually reviewed.

## What is not verified

- **No live Black Desert client was available.** Window identity, saved-layout
  geometry, foreground/visibility gating and DPI behavior were exercised on a
  synthetic borderless window with the real capture and CLI code, not on BDO.
  Do not claim P1 acceptance from these runs.
- **The 300-drop accuracy corpus is still open**, so accuracy is not claimed.
  `vision record` and `vision label` now produce and review it, and
  `vision replay --labels --gate` scores it; reviewing frames is still manual.
  P1 needs ≥99.7 % exact-event accuracy and 0 false accepts on the holdout.
- **P2 is a transport preview, not a live planner.** The Rust bridge has no
  capture producer or native shell wiring yet, so its `/durability` stays at
  the initial values until `publish_reading` is called by an app process. The
  Python-only routes listed above have no Rust implementation; they deliberately
  answer 501 rather than inventing prices, gear imports or grind data. The
  native shell (P4) is not wired, and the native planner is a preview: Big Drops
  and CP Intelligence exist, while the remaining planner views and the P6
  cutover are open. Python remains production.
- **The CP input strip was not visually reviewed.** A window-only capture of the
  strip failed; the page model and key path are tested, but the pixels at
  1120 × 720 and other DPI sizes are not. The Python planner remains production.
- Windows OCR escalation (tier 2) is still not wired into the pipeline. A row
  that the catalog cannot identify is counted as an abstention, never guessed;
  the tier-2 hold types exist but no second reader feeds them yet.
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
  read stays unknown; nothing is invented to fill a gap.
- A still frame never resizes or recognises a row: the fingerprint is taken from
  the source crop, and a resize happens only for a row that needs OCR.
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
cargo clippy --workspace --all-targets
cargo run --release -p vision-cli -- selftest

# WGC pixel probe and end-to-end synthetic OCR probe (Windows):
cargo run --release -p vision-capture --example capture-probe -- --onscreen
cargo run --release -p vision-capture --example live-ocr-probe -- --models spike/models

# PP-OCR spike assets (gitignored):
cd spike && bash fetch-models.sh
```

`cargo test` must pass on any platform: the core, evidence, catalog, receipt,
frame and store crates are platform-free; `vision-pipeline` and `vision-cli`
link ORT; only `vision-capture` links Windows.

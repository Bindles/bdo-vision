# BDO Vision 2.0 — rewrite plan

Status: **decided**, 2026-12-06. P0–P3, the P5 tool-durability producer and the
WP1 native loot producer live in `engine/`; P4 has a working native
tray/HUD/settings shell preview. P6 cutover and the remaining P7 planner views
remain open. The Python app remains the production reader until the P1 gate
passes.

The build-ready definition of done is [the 2.0 Rust specification](V2-SPEC.md).
It turns this phase plan into the RC1 scope, work packages and release gates.

## 1. Decisions

| Question | Answer |
| --- | --- |
| Scope | Rust engine + Rust shell; desktop planners become native; browser only for sharing |
| Language | Rust |
| Native surfaces | Everything native on desktop |
| OCR stack | Research-driven (§4): PP-OCRv6-small + catalog resolution, Windows OCR escalation |
| Private data | Existing footage/clips, plus live capture started by the user |
| Profiles | Open in place, same SQLite schema |
| Locale | English |
| Order | OCR first, then shell |
| Budget | Full parity approved |
| Web | Public planner site with accounts (post-2.0, P8) |

### Estimate revision — read this first

The earlier 60–85 session figure assumed the 1.5 MB planner stayed in the
browser. "Everything native" changes that. The shipped planner is **92 % inline
JavaScript: 1,392,243 bytes across 3,640 dense lines**, and it is the largest
single workstream in the product.

| Workstream | Sessions |
| --- | ---: |
| Engine, OCR, bridge, domain parity, shell, readers, cutover (P0–P6) | 59–88 |
| Native planners and analytics (P7) | 90–140 |
| Public site with accounts (P8) | 20–30 |
| **Total** | **~170–260** |

P7's 90–140 decomposes as ~21k inline-JS statements at ~150–200 statements per
session (105–140), less reuse across views. That is still an estimate, but no
longer a bare one.

That is the honest number for the ten answers given. P1 still delivers the OCR
payoff in roughly three to four weeks. If the total is unacceptable, the cheapest
place to cut is P7 (keep the planner in the browser); that is a scope decision,
not a technical one.

## 2. Measured baseline

From `build/bench_shipped_reader.py` (three runs) and `build/bench_current_ocr.py`:

| Path | Measured |
| --- | ---: |
| Chat loot frame, 4 passes | **0.65–0.98 s** |
| Popup loot frame (3 passes + TSV + line crops) | **1.51–2.20 s** |
| Clean chat feed, 2-pass early exit | ≈ 0.35–0.40 s |
| One Tesseract pass | 170–240 ms |
| Tesseract process start alone | 47–50 ms, inside each pass |
| Python preprocessing | 14–59 ms (1–7 % of the frame) |
| C++ lab, template reader | 13.476 ms median / 20.368 ms p95 |
| C++ lab, peak private / exe | 2.11 MB / 4.57 MB |

Synthetic Times New Roman frames: these are **cost** measurements, not accuracy
claims. The 13.5 ms belongs to the template matcher, not to the design below.

## 3. Target architecture

One process, one UI thread, no subprocess per frame.

```text
vision.exe  (Rust, ~40 MB installed: 21.2 MB model + 17.3 MB ONNX Runtime)
├─ capture   Windows.Graphics.Capture / DXGI on the verified BDO HWND
├─ ocr       PP-OCRv6-small (ort) primary; Windows.Media.Ocr escalation
├─ catalog   exact map + length-bucketed fuzzy margin, versioned with the model
├─ evidence  the only owner of accept / abstain / ledger eligibility
├─ store     SQLite ledger, settings, backups, single-instance lock
├─ bridge    httparse + std threads, every shipped route, /durability preserved
├─ planners  native CP / crafting / gear / imperial / grind / market views
└─ ui        tray, HUD, overlays, panels, settings (egui + Win32)
```

### 3.1 Crates

| Crate | Owns | Must not do |
| --- | --- | --- |
| `vision-core` | Event type, quantity grammar | Touch Windows or OCR |
| `vision-evidence` | Accept/abstain, slots, popup snapshots, pending holds | Accept a candidate its policy rejects |
| `vision-catalog` | Identity: exact map, length-bucketed fuzzy scan, margins, model pairing | Invent a name without a margin |
| `vision-capture` | HWND verification, WGC/DXGI frames, DPI, timestamps, stale/black rejection | Read game memory, send input |
| `vision-ocr` | Normalization, CTC decode, PP-OCRv6 + Windows OCR; resize and bands in P1 | Accept events or write the ledger |
| `vision-receipt` | Full receipt gate, quantity grammar, separator variants | Invent a quantity or name |
| `vision-frame` | Crop fingerprints, LRU text reuse, frame economy | Skip a row whose pixels changed |
| `vision-pipeline` | Feed frame → OCR → receipts → exactly-once events; explicit chat/item-log policy | Read a feed kind it was not told |
| `vision-store` | Ledger, settings, backups, lock | Copy a live database with a file copy |
| `vision-bridge` | loopback HTTP routes, origin/host/CSP, `/durability`, SSE | Touch capture or UI state |
| `vision-planners` | Native CP, crafting, gear, imperial, workerman, grind, market rules | Contain OCR |
| `vision-ui` | Tray, HUD, overlays, panels, tables, charts | Recognise on the UI thread |
| `vision-app` | Wiring, scheduling, budgets, shutdown | Contain domain rules |

`vision-core`, `vision-catalog`, `vision-ocr`, `vision-receipt`, `vision-frame`,
`vision-store`, `vision-pipeline` and `vision-evidence` already exist and are
tested; see `engine/README.md`. `vision-ocr` owns normalization and CTC
decode today; the resize filter (the spike uses `image`'s triangle filter) is
P1's first Paddle-parity fixture, not yet a claim.

### 3.2 Native UI

**Decision: egui + `egui_extras` virtualised tables + `egui_plot`, with raw Win32
for tray, hotkeys and the game overlay.** It is the only toolkit that gets dense
tables, charts and overlays built in reasonable time with no XAML/AOT risk. The
choice is reversible inside `vision-ui`; nothing outside that crate may depend on
it. Slint is the alternative if a more native look matters more than delivery
speed.

Everything native also means the keyboard, focus and scaling contracts currently
covered by `test_ui_smoke` must be re-specified per view. That work belongs in
P4 and P7, not after them.

### 3.3 Public site (P8)

The site is a separate product surface: planner, accounts, saved builds, share
links. Recommended shape:

- **Front end:** the existing planner HTML/JS, cleaned up and served by the site.
  It is already a web product; rewriting it again in Rust buys nothing.
- **Backend:** the stack already scoped in `docs/BACKEND-PLAN.md` — Worker + D1,
  real identity provider, revision-guarded writes, revocable share tokens.
- **Reuse:** if duplicated formulas become painful, compile `vision-planners` to
  WASM and let the site call one engine. Decide at P8 with real duplication data.
- **Privacy:** no captures, profiles, loot history or credentials in share
  payloads. Accounts never receive data the user did not choose to share.

Auth provider selection and Worker/D1 provisioning happen at P8, not now.

### 3.4 Compatibility rails

1. `GET /durability` keeps its exact shape, including `signal`, `instance_id`,
   `session_id`, `observed_at`.
2. `loot-history.sqlite3` and `settings.json` open in place; migrations additive.
3. Single-instance lock, `BDO_VISION_DATA_DIR`, disposable profiles, SQLite-API
   backups.
4. Bridge host/origin validation and `Sec-Fetch-Site` port unchanged.
5. Estimates never enter history; a missed read stays unknown.
6. Exactly one process owns capture and the bridge at a time. Side-by-side work
   uses `--replay` with a separate profile.
7. P1 live acceptance runs with the Python app closed; day-to-day use stays on
   Python until P6.
8. The local bridge remains after P7 as a compatibility API. `/planner` may
   disappear once the native planners and the public site replace it.

## 4. OCR: the researched decision

### 4.1 Chosen stack

**Primary recognizer: PP-OCRv6-small, recognizer-only, Apache-2.0, 20.4 MB,
run in-process through `ort`.**

| Candidate | CPU, small line | English / game UI | Verdict |
| --- | ---: | --- | --- |
| **PP-OCRv6-small rec** | **5.6 ms p50** per pre-cropped ROI | 93.3 % Print-EN; **93.9 % complete-text, 1.75 % CER** on a game-UI benchmark | **Primary** |
| PP-OCRv6-tiny rec | 1.5 ms | 88.4 % Print-EN; 73.5 % complete-text, 11.5 % CER | Rejected: recall |
| Windows.Media.Ocr | 2.9 ms p50 / 3.4 p95 | 86.0 % on game echo fixtures; no confidence score | **Escalation only** |
| SVTRv2-mobile | 12.9 ms | 100 % effective in the same game benchmark | Strong challenger; keep as fallback |
| PP-OCRv5 mobile | 21.2 ms | 86.0 % Print-EN | Superseded |
| Tesseract 5 LSTM | 632 ms/cell in the harness | 84.0 % effective | Removed as a runtime dependency |
| EasyOCR / PARSeq / ABINet / TrOCR / Surya | 31–338 ms, PyTorch/server | mixed | Impractical here |

The two competing numbers that matter: PP-OCRv6-small has **roughly 4× lower
complete-text error than the tiny tier (6.1 % vs 26.5 % miss rate; 1.75 % vs
11.5 % CER) for about 4 ms more per row**, and Windows OCR is fast but has no
confidence output, which makes it unsuitable as the only evidence source.

### Measured in the P0 spike (this machine, 6 Dec 2026)

Release build, `engine/spike`, real row from `tests/fixtures/item-drop-log.png`:

| Measurement | Result |
| --- | ---: |
| Recognizer, 48×480 tight row | **5.3–5.7 ms p50 / 5.7–6.3 ms p95** (six runs) |
| Preprocess (resize + normalize) | 0.1–2.1 ms (0.1 warm, 2.1 first read cold) |
| CTC decode (40 steps × 18,710) | 0.69–0.95 ms |
| **Full row path** | **≈ 5.9–8.1 ms** |
| Recognizer, 48×320 loose row | 3.87–4.10 ms p50 — two characters lost |
| Model load, once | 72.9 ms |
| Batch of 8 rows, 48×480 | 34.9 ms total (4.36 ms/row) |
| Working set, model loaded (not private bytes) | **69.1 MB** |
| Runtime assets | 21.2 MB model + 17.3 MB `onnxruntime.dll` |
| Read of the real row | **"Elixir of Demihuman Hunt x 4" — exact** |

Width is an accuracy lever, not only a speed dial: the same row at 48×320 read
"Elixi of Demiuimin Hunt x 4", while the tight band at 48×480 read exactly. A
loose band shrinks the glyphs, so the reader must crop to the text band.

The model used is Paddle's official `inference.onnx` (18,710 classes). The
RapidAI mirror holds the same weights but is exported at ONNX IR 10, which the
system runtime (1.17) rejects; both load with a vendored ORT 1.31. Batching is a
modest per-row win, not a free multiplier: three rows in one call measured
6.2 ms/row against 7.1 ms for single calls, and the six-row cold frame is two
batches (37.7 ms). The engine batches dirty rows in groups of three and keeps
the single-row path for the common one-new-row frame; `vision bench` proves both
decode the same text in the same order.

### Frame budget (P0)

The chat feed is mostly static, so the pipeline fingerprints each row crop and
recognises only rows whose pixels changed (`vision-frame::RowCache`). Measured on
six 480×48 rows, including fingerprinting, catalog resolution and evidence:

| Frame | Cost |
| --- | ---: |
| Nothing changed | **0.07 ms** |
| One new row | **5.9–6.3 ms** |
| Scrolling (five rows moved, one new) | **5.9–6.2 ms**, one OCR |
| End-to-end event (scroll + new item) | **5.8–6.9 ms**, exactly one event, one OCR |
| Cold, all six rows | **34–39 ms** (5.9–6.1 ms/row) |
| One-new frame at 1 / 2 / 4 / default ORT threads | 26.9 / 14.4 / 8.3 / 5.9 ms |

The warm figure assumes byte-identical crops; animation or subpixel changes
reduce cache hits, so 0.07 ms is an upper bound, not a guarantee.

> **P1 update (9 Dec 2026).** The shipped still path now returns from a
> whole-scan memo before parsing, fingerprints equal rows in place and reuses
> ink bands: **0.013 ms** in `bench`, **0.02 ms** in `replay` (0.39 ms before),
> and **0.02–0.03 ms** for a still `--bands ink` frame (0.48–0.50 ms before).
> One-row and cold-frame costs are unchanged because the ONNX graph is 5.6–6.1 ms
> of a 6.1 ms row; batch 4
> (5.84 ms/row) peaks at 180 MB, so the three-row cap stays. Method and the
> full before/after table are in `engine/README.md`.

A 60 fps frame budget is 16.7 ms, so a typical frame with one new drop fits with
room to spare, and a scroll costs one row because the five moved rows are reused
by fingerprint. A cold six-row read does not fit and must be spread across frames
or taken when the panel changes. Pinning ORT to one thread is 4.6× slower and is
not the lightness lever — keep the default pool and rely on thread priority.
Capture cost is still unmeasured; these are pre-cropped rows.

### 4.2 Why catalog resolution, not free text

Greedy CTC decode, then resolve the result against the item-name catalog with an
edit-distance margin. This is what a game-UI benchmark used to reach **100 %
effective extraction (590 exact + 4 catalog-recovered of 594 cells)**. True
lexicon-constrained CTC beam search is standard in ASR/OCR and is a documented
optimisation, but there is no off-the-shelf Rust OCR decoder for it; build it only
if margin-based resolution misses the gate.

### 4.3 Pipeline

1. **Receipt gate.** Never decode a row that is not a personal receipt. Reject
   third-person lines (`X has obtained …`), trade notices, other players. Bare
   item rows are allowed only in the explicitly configured popup region. Join
   wrapped names when brackets are unbalanced or the next band is a pure `xN`.
2. **Capture.** WGC on the verified HWND, borderless, DPI-correct, timestamped.
   Reject black, stale and occluded frames before recognition.
3. **Geometry + bands.** Saved `gamevariable.xml` positions plus column-projection
   bands (1–2 ms, font-independent). Ink plus the receipt grammar decides what to
   recognise; no second classifier model.
4. **Recognise.** Batch the candidate rows through PP-OCRv6-small. Preprocess
   exactly: height 48, proportional width, **RGB**, `value / 127.5 - 1`.
   A preprocessing mismatch costs more accuracy than model choice.
5. **Answer.** Greedy CTC decode (collapse repeats, drop blank) with the model's
   own dictionary embedded and checksummed.
6. **Resolve.** Exact catalog match, then length-bucketed fuzzy candidates with a margin.
7. **Escalate.** Ambiguous rows go through **one** Windows.Media.Ocr call for the
   whole crop (it returns every line), then resolve again.
8. **Accept or abstain** under §4.4. `vision-evidence` owns the decision.
9. **Anchor.** Events carry the capture timestamp of the first sighting.

### 4.4 Acceptance ladder

| Tier | Condition | Outcome |
| --- | --- | --- |
| 1 | PP-OCRv6 resolves exactly, margin ≥ threshold; quantity explicit and complete | Accept |
| 2 | Ambiguous: escalate to Windows OCR. Both resolve to the same catalog key and quantity | Accept |
| 2h | One resolves exactly, the other resolves to a same-cluster variant with no competing candidate above threshold, **and** the row persists across two frames | Accept via hold |
| 3 | Anything else: disagreeing clusters, fuzzy-only margin, damaged quantity | Abstain, explicit unknown |

Thresholds are fitted on the development half of the labelled corpus and frozen
before the holdout is scored. The release gate stays the repository's existing
contract: **exact-event accuracy ≥99.7 % on 300+ labelled drops**, with precision,
recall, abstention and holdout N reported separately. "Zero false accepts" is
written as "0 on N events".

### 4.5 Pending hold (tier 2h only)

- Keyed by catalog key + explicit quantity + row slot, never raw text.
- Records the **first** frame's capture timestamp; a confirmed event is dated
  there, never at the later frame.
- A different key in that slot discards the hold; the readings are never merged.
- Expires after two scan intervals; an expired hold is an unknown, never a late
  write.
- A hold can never satisfy the empty-panel rule. Only a visible empty capture
  clears the baseline.

### 4.6 Proof

`vision replay --frames DIR --labels labels.json --gate` emits exact-event
correct/missed/extra counts, accuracy, precision and recall, and fails the gate
below 300 labelled events, on any false accept, or below 99.7 % accuracy. The
gate is read-only: it refuses `--db`, rejects labels from another feed, and
skips black/flat frames. The report also carries **abstentions** (receipts the
catalog could not identify), frame latency p50/p95/p99 and peak private memory;
`--json` emits one report object for archiving. A failed gate lists every failed
condition instead of a bare percentage.

P0 sets the budgets from measurement. Measured with `vision bench` on 7 Dec 2026
(6 bands at 48×480, 20–30 repetitions, 20-thread desktop at 68 % load):

| Budget | Target | Measured |
| --- | ---: | ---: |
| p95 recognition, six-row crop | ≤ 60 ms | **38.3 ms** p95 cold frame (37.7 ms p50) |
| Idle private, model loaded | 40–80 MB | **43 MB** |
| Peak private incl. ONNX session | ≤ 120 MB | **113 MB** (77 MB after one row) |

The first inference reserves ONNX Runtime's CPU workspace: 43 MB after model
load, 77 MB after a single row, 113 MB with the shipped three-row batch. The
batch size is not free — batch 4 peaked near 180 MB and batch 8 near 313 MB on
the same host, while per-row cost flattened — so the pipeline caps at three and
a two-batch six-row frame stays at 113 MB. The larger-batch figures are
reproducible with `vision bench --uncapped`, a research-only override; capture
and replay never exceed the cap. Disabling memory patterns did not
lower private memory and measured slower in an uncontrolled same-day comparison.
One run under heavier host load measured 27 ms/row and a 382 ms cold-frame p95,
so the table describes a lightly loaded desktop, not a guarantee. The Python +
Tesseract peak is recorded separately.

**Re-measured 8 Dec 2026** after a code-generation and decode/normalization
pass: cold six-row frame p50 **31.6 ms**, one row **5.9 ms**, still frame
**0.09 ms**, peak private **114 MB**. `engine/README.md` owns the table and the
host-load caveat. The batch cap stays at three. The P0 spike measured the ONNX
graph alone at 5.3–5.7 ms per row, so a 6× row gain needs a different model,
not different Rust. Dynamic int8 cut the file to 5.4 MB but changed decoded
text (`x` → `×`, one lost separator) and failed the batch/single equality
guard, so it is rejected. Against Python's 0.65–0.98 s chat frame, the Rust
path is already 20–30× faster. `--no-arena` / `--low-memory` trades 39 % per-row
time for 60 % lower steady private memory (112 → 45 MB); peak private falls
24 %.

### 4.7 Supply chain (real risk)

- `github.com/microsoft/onnxruntime` was reported returning 404 from 17 Nov 2026,
  including release downloads. **Vendor a pinned `onnxruntime.dll` (or static lib) with its
  SHA-256 and licence in the repo; never download at build or run time.**
- Prebuilt `ort` Windows binaries require x86-64-v3 (Haswell/Ryzen or newer).
  Record the minimum CPU and test the oldest supported machine.
- `ppocr-rs` 0.8.4 is an Apache-2.0 Rust PP-OCRv6 pipeline worth evaluating as a
  reference or accelerator, but it is beta and expects `onnxruntime.dll` beside
  the binary.
- Windows.Media.Ocr is documented by Microsoft as supported with MSIX package
  identity; keep a compatibility path and an explicit unavailable state. It also
  returns no confidence score.
- ONNX Runtime itself is MIT; PP-OCRv6 weights are Apache-2.0. Record both in the
  release notices.

### 4.8 Limits this plan does not hide

- English only until a model and language pack exist for other locales.
- Stylised/UI text remains hard for every model (PP-OCRv6 "Screen" 79.7 %).
  Catalog resolution is what closes the gap for item names; counters and free
  text remain harder, which is why tools and quests keep an independent verifier.
- No accuracy claim survives a font or UI-scale change without a replay run.

### 4.9 Remaining readers

Tools, quests, gear sweep and the CP snapshot use Windows OCR for positioning and
the PP-OCRv6 digit/word head as the independent verifier. Tesseract survives only
as a **test-only oracle in CI** (and behind a development flag) for parity runs;
it is never shipped.

## 5. Phases

| Phase | Deliverable | Exit gate | Sessions |
| --- | --- | --- | ---: |
| **P0** Truth | Workspace, WGC spike, PP-OCRv6 + ort spike, Windows OCR spike, tool/quest frame spike, replay harness, recorder/labeller (`vision record`, `vision label`), catalog/model provenance | Real per-frame cost and accuracy measured; baseline memory recorded; gates fixed from evidence | 5–8 |
| **P1** Loot OCR | Capture setup, bands, receipt gate, primary + escalation, catalog, evidence, SQLite | 300+ drops, exact-event accuracy ≥99.7 %, 0 false accepts on the holdout count, p95 within gate; live acceptance | 10–15 |
| **P2** Bridge | Every shipped route, origin/CSP, `/durability`, embedded legacy planner during migration, legacy browser-state export, SSE | Security tests ported; planner works on the new origin; legacy payload compatible | 8–11 |
| **P3** Domain | Ledger queries, price book, timer earnings, grind sessions, CP/craft/workerman/imperial endpoints | Same numbers as Python on the same profile copy (golden files) | 12–18 |
| **P4** Shell | Tray, hotkeys, HUD, overlays, live panels, settings, lock, backups | UI smoke equivalents, keyboard/focus/DPI, idle CPU/RAM against the P0 baseline | 12–18 |
| **P5** Readers | Tools, quests, gear sweep, CP snapshot | Reference frames read correctly; known-hard cases as documented | 8–12 |
| **P6** Cutover | Open-in-place profiles, rollback, `vision-legacy` for one release | Extracted-package self-check plus one full real session | 4–6 |
| **P7** Native planners | CP, crafting, gear, imperial, workerman, grind, market, big drops, fairy, charts; import of existing browser `localStorage` state | Parity versus the shipped planner for rules and numbers; one view at a time | 90–140 |
| **P8** Public site | Planner site, accounts, saved builds, share links, D1 | Auth and ownership tested on two accounts; no private data in share payloads | 20–30 |

**Total ~170–260 sessions.** P1 is the only phase that matters to the OCR
decision and lands first.

**P0/P1 status:** cost and frame economy are measured (§4.1); the engine now
has a working Windows capture path, saved-layout geometry, ink bands, batched
row recognition, a profile lock with verified backups, and a CLI (`doctor`,
`capture`, `record`, `label`, `replay`, `bench`, `bridge`, `backup`, `export`). The
workspace holds **493 passing Rust tests, 0 failed, 8 ignored** plus the local
real-model, Windows OCR and desktop-window regressions (`cargo test -p vision-cli
--test model_batch -- --ignored`, the tool-reader test, `cargo test -p vision-ocr
windows_ocr::tests -- --ignored` and `cargo test -p vision-cli --test
desktop_loot -- --ignored`) —
`vision-core`, `vision-catalog`, `vision-ocr`, `vision-receipt`, `vision-frame`,
`vision-store`, `vision-pipeline`, `vision-evidence`, `vision-capture` and
`vision-cli`. WGC matched painted pixels exactly and copied 240×160 in 0.90 ms;
five consecutive synthetic live runs counted one scroll exactly once; the real
`vision capture` command wrote one `Black Pearl x5` to a disposable profile
while the real 19,025-row profile stayed untouched. The default Item Drop Log
path counts the rows already visible when capture starts (as Python does), then
the scroll adds exactly one row; a disposable ledger held the five rows in order
and `--json` stdout was pure JSON. `vision record` waited for two empty panels,
wrote an empty baseline plus two changed frames, and `vision label` reviewed
them; `vision replay --labels` scored 5/5 with zero extras in 54.4 ms, while
`--gate` correctly failed a five-event corpus; a gate run with `--db` was
rejected and the ledger stayed five rows. `capture --record` shares the same
empty-baseline gate. A second replay backed up the ledger before appending. `--feed item-log` is explicit, so a chat trade line
cannot become loot; rare-log bare rows are accepted as `Rare drop`.

This remains a **P1 preview**. WP1 now runs the same capture → pipeline →
evidence → SQLite path inside `vision desktop --loot-reader`; the bridge owns
the profile lock and native Start/Pause/Stop controls change scheduling only. The ignored desktop
tests cover chat, item-log and rare-log rows, exact ledger contents, a
second-owner refusal and every existing frame fixture. The 300-drop accuracy
corpus is still open, so no accuracy claim is made; reviewing frames is still
manual, but `vision label` and `vision replay --labels --gate` now produce and
score `labels.json`.

**P2 status:** the bridge transport is ported in `vision-bridge` and exposed as
`vision bridge`: paired Host/Origin rules, CSP and the shipped protective
headers, `/durability` and `/health`, the planner/Fairy pages, read-only
snapshots, `/ack`, `/show`, SSE and the eight-worker/framing/timeout limits.
Forty real-loopback HTTP regressions plus a CLI smoke test pass. The
route inventory lives in one registry (`route_specs()`), and the suite walks
all 37 served routes, so a registry entry cannot silently become a 404 or an
unlisted 501. The SSE test also proves a newer stream closes the old one,
matching Python's takeover instead of leaking worker slots on reconnect.

**P3 status:** `vision-planners` ports the local domain contracts and the
bridge serves them: the price-book cache and validated market writes, timer
earnings, retained grind detail, craft model/panel validation, the CP report
and inverse target plan, Workerman discrete-job modeling from the cached
reference, and gear backup validation/save/load. A Python-generated golden
fixture from a synthetic temporary database pins prices, activity, craft, CP,
Workerman and gear outputs; the Rust test replays the same seed and compares
full JSON with integer-field type checks. The P3 exit gate covers these local
contracts; the live readers are a P5 preview, not part of that parity gate.
`/stream`, `/grind-command`, `/cp-read`, `/gear/ocr` and `/gear/sweep` are now
native as well; no bridge route answers 501. The live readers keep the Python
status/JSON contracts. `/stream` serves the existing OBS asset. `/grind-command`
validates and queues for the native session owner, which publishes local
no-run/live stream snapshots and an empty-loot `crafting_loot` snapshot. `/cp-read` queues one
snapshot and a single background worker captures the small default HUD strip
only after three seconds, publishes values only when two Tesseract passes agree,
and otherwise publishes `rejected` with no values. `/gear/ocr` validates the
catalog and 6-megapixel image bound before OCR and requires review of every
candidate; `/gear/sweep` is a bounded, user-started job with `review`,
`cancelled` and `error` terminal states. Lite Use rejects new OCR and cancels a
sweep. `/craft-quotes` and `/craft-market` read cached provider
details or bridge-written base quotes and answer 503 when neither exists; they
never invent a price. A cached detail must match the bundled craft item name,
keeps its original timestamp, and `/craft-market` returns `complete` plus
`missing` instead of presenting a partial cache as the whole market. Read
routes open SQLite read-only and never create the price schema. `workerman.normalize`
is ported, while the GitHub refresh download stays Python-only. P7's rule ports
now include Big Drops classification/heat/journal, Fairy Codex observations,
Imperial box comparisons with a Python golden fixture, and browser-state import.
The shared native planner host and its Big Drops, CP, Imperial, Market, Fairy,
Gear and Workerman views are `vision planner`; the remaining native views and
the cutover remain open.
Market region browsing and cache reload do not fetch provider prices. The
explicit **REFRESH QUOTES** action uses the existing Arsha provider path and
writes only positive quotes and provider details; unknown prices stay unknown.
A Python-generated fixture pins the general cached Market rows and unknown
counts against `PriceBook.all()` and the shipped browser quote parser. The
Python planner and browser keep their live-quote paths.

Domain writes take the advisory profile lock, so a concurrent Python owner gets 503 instead
of a racing write. The standalone bridge now owns the explicit CP/equipment
reader worker, but it still has no tool capture producer unless started with
`--tool-reader`; a native app must call `Bridge::publish_reading` to make
`/durability` live. The native session owner is timer-only: it applies start,
pause and finish and publishes no invented loot. The separate
`--loot-reader` producer writes accepted ledger rows. The native shell (P4) is a
working preview, the native planner host (P7) has seven views, and Python remains
the production reader until P6.

P7 now has a browser-state handoff. CP Intelligence exports the saved
`vision-gear-v1`, `vision.craft.studio.v1`, `vision.craft.roadmap.v1`,
`vision.craft.workspace.v1`, `vision.craft.simulator.v1` and
`vision-cp-plan-v1` values as one
`bdo-vision-planner-state/v1` file. `vision import-state` also accepts a raw key
map, the gear **Export builds** file and the crafting **Export plans** file. It
sanitizes the values with the existing browser-state rules and writes only a
bounded, atomic `<profile>/planner-state.json`; it never opens or creates the
ledger. A malformed value stays absent, an empty import writes nothing, and a
native view must treat a missing state as unknown. The CP, Imperial, Gear and
Workerman views read this file today; the remaining native views stay open, so "open in
place" covers browser state and not only
SQLite.

**P4 status (working preview):** `vision desktop` starts the same bridge and
verified tool reader as `vision app`, then owns a native Win32 message loop with
a tray icon, a click-through status HUD anchored to the verified game window,
global hotkeys and a settings window. Settings are bounded, atomically saved and
contain only HUD/hotkey/opacity preferences. The HUD reads a host snapshot; it
never captures or recognizes on the UI thread, and shows counts only for a
producer row marked active; paused or closed readers stay visibly historical.
Settings support keyboard traversal, the tray survives Explorer restarts, hotkey
bindings are configurable in `shell-settings.json` with per-action fallback, and a
browser `/show` request opens the dashboard through the native host. `vision
app` remains the browser-dashboard path. Both paths start the native session
owner, so `/stream-state` and `/grind-command` work outside bridge tests. With
`--loot-reader`, the desktop-owned producer writes the ledger; the session
snapshot stays timer-only and does not read it. Without the flag, the loot
snapshot stays explicitly empty.
The tray and settings window expose Start/Pause/Stop for that producer, and a
second process is refused while the bridge owns the profile lock.

The full P4 surface is not complete: the Python app's reveal/craft overlays,
live panels, the remaining native planners, plus complete settings-DPI parity,
are still open. The shell has been exercised against a
synthetic BDO-named window and a disposable profile; live BDO placement,
multi-monitor movement and full overlay behavior still need game testing.
`/planner` continues to serve the legacy browser planner.

Rollback: Python stays runnable while the new binary is gated. `vision.exe` never
mutates a profile it has not backed up. A failed gate means no release.

## 6. Data acquisition

The user has clips and footage, and offered live screen capture during grinding
and crafting. Both are usable, under these rules:

- **Never drive the game.** No synthetic input, no automation. The user starts
  and stops capture; the reader only observes a verified, visible BDO window.
- **Nothing private enters the repository.** Clips, frames, labels and reports
  live in the profile (`%USERPROFILE%\.bdo-vision\recordings\…`), which is outside
  git and excluded from release packaging.
- **`vision record`** writes a clip plus a manifest: window identity, client size,
  UI scale, monitor DPI, timestamps, and the capture area used. Two consecutive
  verified-empty scans gate the start of each labelled recording; the confirming
  empty frame is saved as the `[]` baseline. `capture --record` uses the same
  gate. `--allow-nonempty` is the explicit override when the panel is already
  occupied.
- **`vision label`** writes `labels.json` using the existing convention: `null`
  is unreviewed, `[]` is reviewed with no new events. Repeated identical drops
  stay separate events.
- **Minimum corpus:** 300 event-labelled drops for the gate, plus 300–1,000 row
  crops for fine-tuning, across two or three UI scales and both wrap heights.
- The recorder and labeller are **P0 deliverables**, not later conveniences:
  the P1 gate cannot be measured without them.
- What I can do directly: inspect clips the user points me at, score them, and
  report precision/recall. What I will not do: capture their screen unprompted.

## 7. Risks

| Risk | Mitigation |
| --- | --- |
| Estimate was based on the planner staying web | Revised to ~170–260; P7 is an explicit, separable workstream, now including browser-state import |
| PP-OCRv6 ONNX exports are IR 10 | Windows' system ORT is 1.17 (IR 9): vendor ORT 1.31+ and pin the model, never the system DLL |
| Model quality on outlined text | PP-OCRv6-small + catalog margins + Windows OCR escalation + abstention; fine-tune on private rows |
| Preprocessing mismatch | Exact PP-OCR preprocessing, parity fixtures, one golden crop test |
| onnxruntime supply chain | Vendored, checksummed runtime; no build-time download |
| x86-64-v3 requirement | Publish the minimum CPU; test the oldest supported machine |
| Windows OCR MSIX/identity | Explicit unavailable state; compatibility path |
| In-process OCR hang | Worker watchdog, per-call deadline, flag-gated out-of-process fallback until P1 passes |
| Native planner scope creep | One view at a time, parity tests first, no restyling during the port |
| Public site privacy | No captures/history in payloads; revocable share tokens; owner checks on every read |
| Dual-run lock/port conflict | One capture/bridge owner; `--replay` for side-by-side |
| Font or UI-scale change | Learned recognizer, font-independent bands, replay before claiming accuracy |

## 8. Open decisions

1. **P7 remaining order:** Craft, Grind or Home/Command Center next after the seven exported views?
2. **P8 launch shape:** read-only share links first, or accounts and sync together?
3. **UI look:** egui default styling, or invest in a custom theme in P4?
4. **Minimum CPU:** which oldest machine must still run it?

None blocks P0/P1.

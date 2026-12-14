# 05 · OCR architecture and accuracy rules

## There are several readers

| Reader | Production path | Distinct responsibility |
| --- | --- | --- |
| Loot | `loot_capture.py` → `item_events.py` → snapshot/ledger | Personal obtained-item messages and item-drop feeds |
| Automatic tools | `tool_reader.py` → `ToolInventory` → controller gate | Locate tools, verify durability, identify current tool |
| Manual durability region | `app.py`, `ocr_parser.py`, `spatial_ocr.py` | Existing region-based craft reading and conservative timer acceptance |
| Quests | `guild_quest.py` → `GuildQuestProgress` | Scope Guild/Daily/Bonus counters and track observed progress |
| Equipment | `gear_sweep.py`, `gear_ocr.py` | On-demand tooltip and image import, followed by review |

All use local image/text recognition. `ocr_runtime.run_ocr` limits OpenMP threads to one and gives subprocesses below-normal scheduling priority on Windows. That reduces interference but does not prove zero FPS impact. Every pass must have a timeout and a finite work budget. Do not add an always-running web worker or native reader merely because one is available.

## Accuracy means both precision and recall

Precision asks whether accepted events are correct. Recall asks how much real loot or progress was missed. Requiring agreement improves precision but may reduce recall. Never improve a headline recall number by accepting damaged quantities, borrowing a nearby quest counter or inventing hidden loot. Record false positives, false negatives, unresolved items and latency separately.

Two transformations of the same image are not statistically independent observations. Their agreement is a practical consistency check, not a proof of truth. Timed frames add evidence of change but can still be affected by camera motion, occlusion and correlated recognition errors.

## Fixed-position glyph experiments

`scripts/analyze_glyph_renders.py` compares raw crop hashes and thresholded
text masks for labeled single-row images. Supply a fixed pixel box and label
file from a private recording. A contiguous run counts adjacent accepted
frames, not unique drops. Background motion affects raw hashes. Text color,
fade, UI scale, antialiasing, occlusion and label errors affect masks. Treat
machine-generated labels as hypotheses rather than ground truth.

`scripts/benchmark_glyph_masks.py` compares masked templates from a separate
recording against labeled single-row observations. It reports matches,
disagreements, abstentions and total wall time including image loading. It is
a research benchmark, not a production reader or a session-accuracy test.
Use independently transcribed labels and score distinct events before drawing
accuracy conclusions. Keep capture images and labels private.

`scripts/analyze_capture_manifest.py` summarizes saved capture gaps, timing,
and exact pixel changes in each feed. Changes include background motion and
cannot be equated with loot arrivals. Older manifests do not count OCR calls.

## Coordinates and capture time

Windows capture bounds are `(window_id,left,top,right,bottom)`. User-selected regions are generally `(x,y,width,height)`. Tool regions are relative to the verified client image; adapters add the client origin exactly once. A crop stored in image coordinates must not be reinterpreted as desktop coordinates. Test nonzero monitor origins and moved windows.

Use the screenshot's timestamp to anchor accepted values. Worker completion time includes OCR latency and cannot be substituted. When BDO loses focus during a tool crop batch, discard the batch. Quest reading may use a visible uncovered background game area, but must verify the exact region is not occluded.

Capture Setup reads the newest account-level `gamevariable.xml` from BDO's
saved Documents layout. **Align to saved UI** checks the Item Log, Rare Item
Log and personal text-feed positions before each loot capture. It resets feed
baselines when the active capture area moves. The default guild quest reader
also follows the saved quest widget. Its cached small card is discarded if the
widget moves. A UI map shows these areas and the minimap, refreshing when the
saved layout changes. Save changes in BDO Edit UI before discovery. On first
setup, a visible game and valid saved layout populate missing item areas
automatically. Existing tracking remains off until the user enables it.

The map requires a visible verified BDO window, matching saved resolution,
supported corner anchors and valid UI scale. The resulting boxes use the
current client origin. Unknown and hidden areas remain unavailable. Selecting
a loot area manually turns off automatic alignment. A saved location is a
candidate until the reader sees loot, and an overlapping window still blocks
screen capture. Text-feed discovery requires one visible separate chat panel
with personal item messages enabled. Tool labels are located separately in
the current game image.

## Debugging a miss

Open the reader for that feature, request a scan and return to BDO so the app is not covering the source. First inspect the image: does it include the complete intended text? Then inspect recognized text, scoped fields and the rejection reason. If the image is wrong, fix discovery or geometry before changing digit recognition. If text is readable but rejected, add the exact text as a synthetic parser regression. If OCR itself is wrong, keep a private annotated frame and compare bounded preprocessing alternatives.

The Tool viewer displays the discovery scene or current label crops, verified fields, anchor, status and bounded raw OCR output. The Quest viewer displays the actual resized input, two-pass text and accepted result. Exact-pixel cache hits may have no new raw tool text; they still show the image and verified result. Closing a viewer releases its preview; reopening cannot display an old worker's result.

## Acceptance and evidence levels

A recognized string is a candidate. Two matching valid numeric reads produce a verified durability field. Place Mode proximity produces an initial tool selection. Repeated plausible decreases or a valid timed comparison produce use confirmation. The UI must preserve those distinctions. Quest values are last seen, not estimated. Gear imports require review. Missing and stale values stay explicit.

No complete real-world accuracy claim is made by the regression suite. Saved bright-background guild text remains a known difficult case. [Testing](11-testing.md) explains the distinction between generated fixtures, private replay evidence and a live game check.

## Future capture option

Test Windows Graphics Capture against a verified BDO window in borderless
mode. Compare fresh frames with the game visible, covered, minimized and in
native tray mode. Validate client-area coordinates and DPI before cropping.
Reject missing, stale or black frames. Keep the current screen capture path
for unsupported configurations. This is a possible window-frame source.
Production does not use it yet.

[Microsoft window capture API](https://learn.microsoft.com/en-us/windows/win32/api/windows.graphics.capture.interop/nf-windows-graphics-capture-interop-igraphicscaptureiteminterop-createforwindow)


## Tool and loot coordination

Use verified counter changes to resolve competing utensil labels. A Place
Mode reading can start a provisional countdown only with one eligible
candidate. Competing verified changes and conflicts between position and
wear leave selection unresolved. Retain the previous countdown as an estimate.

Tool and loot reads take turns. Loot freezes the tool session context at
capture and uses the accepted ledger event for craft attribution. A tool swap
before OCR returns can leave the loot row saved without attaching it to the
replacement tool. Expired attempts release their UI state and cannot publish
late results. A stalled worker must exit before its reader starts another one.


## Independent panels and production accuracy replay

The primary loot feed controls capture availability. Optional rare-panel visibility and size are checked independently, before and after its capture. An unavailable rare panel produces an explicit error while main-feed events continue. Its previous baseline is retained; unavailable pixels never become an empty panel. This avoids letting a covered optional panel stop all tracking, but does not recover loot that disappeared while covered.

The replay engine uses `recognize_feed` for both chat and popup feeds. `--windows-ocr` enables the same positioned recovery used by the app; it does not substitute the experimental popup reader. Start recordings with two independently verified empty frames. Label new events for every paired frame; `null` is unreviewed, while `[]` means reviewed with no new events. Repeated identical drops remain separate events. Incorrect quantities count as both a missed expected event and an extra emitted event.

Run from a source checkout, with your local manifest and installed catalog:

```powershell
python scripts/benchmark_loot.py recording/manifest.json --tesseract "C:/Program Files/Tesseract-OCR/tesseract.exe" --catalog catalog.json --report replay-report.json --gate
```

Omit `--catalog` to use built-in names. For optional OS recovery add `--windows-ocr build/native/vision-windows-ocr.exe`. Reports contain per-frame outputs and reader timings. The gate requires uninterrupted timestamped capture and at least 300 labeled drops, with exact-event accuracy at least 99.7%. This is an empirical sample gate, not a statistical population guarantee. Measure sustained live capture separately: a slow offline replay can read every frame even when the live app could not keep up. Keep recordings, labels, reports and screenshots private; never include them in release assets.


## Popup contrast recovery

Popup line verification preserves the original RGB crop and compares two luminance masks (170 and 190) instead of reusing whole-panel autocontrast and its inverse. Two matching parses remain required. A November 12 private live replay recovered one exact popup missed by the old reader; other sampled frames were unchanged. This narrow result does not demonstrate session accuracy. Live Edit UI inspection confirmed that saved Item Log and Rare Log positions matched the widgets. The outstanding problems include short popup lifetimes, scenery behind fading text, and reader duration; do not diagnose these as a map mismatch solely because a capture contains scenery.

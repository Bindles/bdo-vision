# Loot tracker prototype handoff

Build a standalone, low-resource BDO loot tracker only. Exclude crafting, tool durability, market planning, dock, and gear.

## Product target

Automatically discover BDO's Item Log, Rare Item Log, and personal System/PrivateItem chat from saved Edit UI layout. Track exact item, quantity, timestamp, confidence, capture gaps, duplicates, and unknown rows. Use opaque personal loot chat as durable primary feed; popup and rare panels corroborate quickly and must never double-count. A covered optional panel must not stop the primary feed. Never turn unreadable rows into invented loot.

## Existing map support

`desktop/loot_layout.py` reads newest saved `gamevariable.xml`. This was visually verified in BDO Edit UI:

| Widget | Current verified rectangle |
| --- | --- |
| Item Log | `519,265,350,300` |
| Rare Item Log | `357,134,420,84` |
| Personal text feed | `1149,723,468,281` |

The map is correct. Live failure is OCR under transparent/fading text and short popup lifetime, not coordinate discovery.

## Private replay corpus already available

All are local under `build/`, ignored by Git, and must never be published or packaged. They give enough screenshots to iterate without needing the user.

| Folder | Frames | Use |
| --- | ---: | --- |
| `build/accuracy-craft-20261109-214531` | 1,169 | Fast craft/drop cadence; glyph training labels included |
| `build/accuracy-craft-reference-20261109-214633` | 1,169 | Paired craft reference; label timeline and reader probes included |
| `build/accuracy-grind-garmoth` | 522 | Grinding with Garmoth reference context |
| `build/accuracy-grind-garmoth-configured` | 291 | Garmoth run after capture setup |
| `build/accuracy-live-20261111-grind` | 635 | Live grind run |
| `build/accuracy-sinners-live` | 1,485 | Long live grind run |
| `build/live-20261112-map-check` | 110 | Verified current widget map; visible text feed and popups |

Manifests contain timestamps and captures, but their `expected` values are not labeled. Treat them as development/regression corpus only. Keep a separate manually audited subset for the accuracy gate.

## Current code and findings

- `desktop/loot_capture.py`: production OCR. New RGB/two-threshold popup recovery recovered one exact `Corrupt Power Source x12` missed by the old path; insufficient for an accuracy claim.
- `desktop/loot_tracker.py`: ordered snapshot/dedup logic.
- `desktop/loot_panels.py`: independent primary and optional panel capture.
- `desktop/loot_positioned.py`: optional Windows OCR physical-row recovery.
- `scripts/capture_loot_benchmark.py`: continuous private capture.
- `scripts/benchmark_loot.py`: production-reader scorer for misses, extras, wrong quantities, gaps, and per-frame timing.

Native glyph reader is experimental. Use it only after it beats production OCR on the same audited corpus.

## Proof gate

For a finished claim: capture uninterrupted live sessions, independently audit at least 300 unique drop events against Garmoth or manual evidence, and require exact event accuracy >=99.7%, counting wrong quantities as errors. Report misses, extras, latency, CPU, private memory, capture gaps, and unreadable rows. Synthetic tests and unlabeled screenshots never satisfy this gate.


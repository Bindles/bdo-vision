"""Generate the compact Imperial parity fixture from the shipped Python planner.

Run from the repository root:

    python engine/tools/imperial_golden.py

The fixture keeps the full row count and an FNV-1a checksum of every row, so the
Rust test still compares the complete sorted result. It stores only three sample
rows per list for readable failure messages. The checksum uses exact f64 bits
because the port mirrors Python's operation order; investigate any mismatch
before changing the hash. Quotes are synthetic and keyed by exact item ID; no
profile, market cache or ledger is read or written.
"""

import argparse
import json
import struct
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "desktop"))

from craft_economy import craft_spec  # noqa: E402
from imperial_planner import imperial_ranks  # noqa: E402

FIELDS = [
    "boxRecipeId",
    "quantity",
    "payout",
    "cost",
    "perBox",
    "profit",
    "inStock",
    "runs",
    "recipeId",
    "name",
]
CASES = [
    ("base-available", "available", 1, {"cooking": 0, "alchemy": 0}, False),
    ("guru-available", "available", 245, {"cooking": 1500, "alchemy": 3000}, True),
    ("base-missing", "missing", 1, {"cooking": 0, "alchemy": 0}, False),
    ("guru-missing", "missing", 245, {"cooking": 1500, "alchemy": 3000}, True),
    ("base-mixed", "mixed", 1, {"cooking": 0, "alchemy": 0}, False),
    ("guru-mixed", "mixed", 245, {"cooking": 1500, "alchemy": 3000}, True),
]
OFFSET = 0xCBF29CE484222325
PRIME = 0x100000001B3
MASK = 0xFFFFFFFFFFFFFFFF
QUOTE_RULE = {
    "price_base": 100,
    "price_mod": 100,
    "stock": {
        "available": 10_000_000,
        "missing": None,
        "mixed": {"even": 0, "odd": 10_000_000},
    },
}


def quotes_for(spec, stock):
    quotes = {}
    for key in spec["items"]:
        ident = int(key)
        quote = {
            "price": QUOTE_RULE["price_base"] + ident % QUOTE_RULE["price_mod"]
        }
        if stock == "mixed":
            value = QUOTE_RULE["stock"]["mixed"]["odd" if ident % 2 else "even"]
        else:
            value = QUOTE_RULE["stock"].get(stock)
            if stock not in QUOTE_RULE["stock"]:
                raise SystemExit(f"unknown stock mode {stock}")
        if value is not None:
            quote["stock"] = value
        quotes[key] = quote
    return quotes


def add(hash_value, data):
    for byte in data:
        hash_value = ((hash_value ^ byte) * PRIME) & MASK
    return hash_value


def add_value(hash_value, value):
    if value is None:
        return add(hash_value, b"n")
    if isinstance(value, bool):
        return add(hash_value, b"b1" if value else b"b0")
    if isinstance(value, str):
        encoded = value.encode("utf-8")
        hash_value = add(hash_value, b"s")
        hash_value = add(hash_value, struct.pack(">I", len(encoded)))
        return add(hash_value, encoded)
    if isinstance(value, (int, float)):
        hash_value = add(hash_value, b"d")
        return add(hash_value, struct.pack(">d", float(value)))
    raise SystemExit(f"unsupported fixture value {value!r}")


def digest(rows):
    hash_value = OFFSET
    for row in rows:
        for field in FIELDS:
            hash_value = add_value(hash_value, row.get(field))
    return f"{hash_value:016x}"


def sample_indices(rows):
    count = len(rows)
    if count == 0:
        return []
    # The digest checks every row. The first, middle and last rows give a
    # readable failure without storing the full sorted lists.
    return sorted({0, round((count - 1) / 2), count - 1})


def compact_list(rows):
    return {
        "count": len(rows),
        "digest": digest(rows),
        "samples": [
            [index, [rows[index].get(field) for field in FIELDS]]
            for index in sample_indices(rows)
        ],
    }


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument(
        "--output",
        type=Path,
        default=ROOT
        / "engine/crates/vision-planners/tests/fixtures/imperial-golden.json",
    )
    args = parser.parse_args()

    spec = craft_spec()
    fixture = {
        "schema": 2,
        "generated_from": "desktop/imperial_planner.py",
        "generator": "tools/imperial_golden.py",
        "fields": FIELDS,
        "items": len(spec["items"]),
        "quote_rule": QUOTE_RULE,
        "cases": [],
    }
    for name, stock, boxes, mastery, guru_only in CASES:
        quotes = quotes_for(spec, stock)
        result = imperial_ranks(
            quotes, boxes=boxes, mastery=mastery, guru_only=guru_only
        )
        fixture["cases"].append(
            {
                "name": name,
                "stock": stock,
                "boxes": boxes,
                "mastery": mastery,
                "guru_only": guru_only,
                "result": {
                    kind: {
                        mode: compact_list(result[kind][mode])
                        for mode in ("buy", "craft", "craftInStock")
                    }
                    for kind in ("cooking", "alchemy")
                },
            }
        )

    args.output.write_text(
        json.dumps(fixture, separators=(",", ":"), ensure_ascii=False) + "\n",
        encoding="utf-8",
    )
    sample_count = sum(
        len(mode["samples"])
        for case in fixture["cases"]
        for kind in ("cooking", "alchemy")
        for mode in case["result"][kind].values()
    )
    print(
        f"wrote {args.output} ({args.output.stat().st_size} bytes, "
        f"{len(fixture['cases'])} cases, {sample_count} sample rows)"
    )


if __name__ == "__main__":
    main()

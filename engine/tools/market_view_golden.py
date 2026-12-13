"""Generate the general market-view parity fixture.

The cache is a temporary synthetic database: no profile, loot history or live
quote is read. Expected prices come from the shipped `PriceBook.all()` view.
The browser half runs the shipped `craftMarketBaseQuotes` parser from
`bdo-market-intelligence.html` on synthetic provider rows, so the common price,
ID and stock fields are checked on both sides. The raw provider rows are kept
so the native live collector can be checked against the browser parser.
Browser-only live fields have no cache column and stay outside this row
comparison. The fixture also records the shipped Python failure for a malformed
detail and the rows Python still reads from the other region.

Run from the repository root:

    python engine/tools/market_view_golden.py
"""
import json
import sqlite3
import subprocess
import sys
import tempfile
from contextlib import closing
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "desktop"))

from price_book import PriceBook  # noqa: E402

STAMP = "2026-12-10T10:00:00+00:00"
ITEMS = [
    ("NA", 1, "Ash Timber", 2),
    ("NA", 2, "Iron Ore", 2),
    ("NA", 3, "Silver Azalea", 2),
    ("NA", 4, "Stale Detail", 2),
    ("NA", 10, "Vendor Only", 1),
    ("NA", 20, "Shared Item", 2),
    ("EU", 3, "EU Item", 1),
    ("EU", 4, "EU Catalog Only", 1),
    ("EU", 20, "Shared Item", 2),
]
QUOTES = [
    ("NA", "Ash Timber", 1250, STAMP),
    ("NA", "Iron Ore", 700, STAMP),
    ("NA", "Quote Only", 777, STAMP),
    ("NA", "Stale Detail", 400, STAMP),
    ("NA", "Shared Item", 1111, STAMP),
    ("EU", "EU Item", 300, STAMP),
    ("EU", "EU Quote Only", 88, STAMP),
    ("EU", "Shared Item", 2222, STAMP),
]
DETAILS = [
    (
        "NA",
        1,
        {
            "id": 1,
            "name": "Ash Timber",
            "price": 1250,
            "stock": 9,
            "daily_volume": 3.5,
            "source": "Central Market (NA)",
            "price_basis": "market",
        },
    ),
    (
        "NA",
        99,
        {
            "id": 99,
            "name": "Stale Detail",
            "price": 400,
            "stock": 1234,
            "daily_volume": 55,
            "source": "Wrong identity",
        },
    ),
    (
        "EU",
        3,
        {
            "id": 3,
            "name": "EU Item",
            "price": 300,
            "stock": 0,
            "source": "Central Market (EU)",
            "price_basis": "market",
        },
    ),
]
VENDOR = (10, "Vendor Only", 999, STAMP, "https://bdocodex.com/us/item/10/")
MALFORMED = ("NA", 1, "not json")
BROWSER_PAYLOADS = {
    "NA": [
        {
            "id": 1,
            "sid": 0,
            "name": "Ash Timber",
            "basePrice": 1250,
            "currentStock": 9,
            "totalTrades": 42,
            "lastSoldPrice": 1260,
            "priceMin": 1200,
            "priceMax": 1300,
        },
        {"id": 1, "sid": 1, "name": "Ash Timber +1", "basePrice": 9999},
        {"id": 2, "sid": 0, "name": "Iron Ore", "basePrice": 700, "totalTrades": 5},
        {"id": 9, "sid": 0, "name": "Unrequested", "basePrice": 42},
        {"id": 20, "sid": 0, "name": "Shared Item", "basePrice": 1111},
    ],
    "EU": [
        {
            "id": 3,
            "sid": 0,
            "name": "EU Item",
            "basePrice": 300,
            "currentStock": 0,
            "totalTrades": 2,
        },
        {"id": 20, "sid": 0, "name": "Shared Item", "basePrice": 2222},
    ],
}
BROWSER_IDS = {"NA": [1, 2, 20], "EU": [3, 20]}


def build_database(path):
    PriceBook(path)
    with closing(sqlite3.connect(path)) as db, db:
        db.executemany(
            "INSERT INTO market_items VALUES (?,?,?,?)",
            ITEMS,
        )
        db.executemany(
            "INSERT INTO market_quotes VALUES (?,?,?,?)",
            QUOTES,
        )
        for region, ident, payload in DETAILS:
            db.execute(
                "INSERT INTO market_quote_details VALUES (?,?,?)",
                (region, ident, json.dumps(payload)),
            )
        db.execute("INSERT INTO vendor_quotes VALUES (?,?,?,?,?)", VENDOR)


def browser_views():
    """Run the shipped browser market quote parser on synthetic provider rows."""
    script = (
        "const fs=require('fs'),vm=require('vm');"
        "const html=fs.readFileSync('bdo-market-intelligence.html','utf8');"
        "const block=html.split('/* OWNED CRAFT_MARKET_DESK_JS START */')[1]"
        ".split('/* OWNED CRAFT_MARKET_DESK_JS END */')[0];"
        "const context={console,AbortSignal,setTimeout,clearTimeout,"
        "fetch:async()=>{throw Error('network disabled')}};"
        "vm.createContext(context);vm.runInContext(block,context);"
        "const input=JSON.parse(fs.readFileSync(0,'utf8')),out={};"
        "for(const [region,spec] of Object.entries(input))"
        "out[region]=context.craftMarketBaseQuotes(spec.payload,spec.ids,region);"
        "console.log(JSON.stringify(out));"
    )
    request = {
        region: {"payload": BROWSER_PAYLOADS[region], "ids": BROWSER_IDS[region]}
        for region in ("NA", "EU")
    }
    output = subprocess.check_output(
        ["node", "-e", script], input=json.dumps(request).encode(), cwd=ROOT
    )
    quotes = json.loads(output)
    return {
        "source": "bdo-market-intelligence.html:craftMarketBaseQuotes",
        "payloads": {
            region: {"ids": BROWSER_IDS[region], "rows": BROWSER_PAYLOADS[region]}
            for region in ("NA", "EU")
        },
        "views": {region: {"quotes": rows} for region, rows in quotes.items()},
    }


def counts(region):
    item_names = {name for seed_region, _, name, _ in ITEMS if seed_region == region}
    quote_names = {
        name
        for seed_region, name, price, _ in QUOTES
        if seed_region == region and price > 0
    }
    return {
        "rows": len(item_names | quote_names),
        "priced": len(quote_names),
        "unknown": len(item_names - quote_names),
    }


def main():
    with tempfile.TemporaryDirectory() as folder:
        path = Path(folder) / "history.sqlite3"
        build_database(path)
        book = PriceBook(path)
        views = {
            region: {
                "counts": counts(region),
                "prices": book.all(region),
            }
            for region in ("NA", "EU")
        }
        with closing(sqlite3.connect(path)) as db, db:
            db.execute(
                "UPDATE market_quote_details SET payload=? WHERE region=? AND id=?",
                (MALFORMED[2], MALFORMED[0], MALFORMED[1]),
            )
        try:
            PriceBook(path).all("NA")
        except json.JSONDecodeError as error:
            python_error = type(error).__name__
        else:
            raise RuntimeError("a malformed quote detail did not fail Python")
        python_eu_rows = len(PriceBook(path).all("EU"))
    fixture = {
        "schema": 1,
        "source": "desktop/price_book.py:PriceBook.all",
        "note": (
            "Synthetic cache generated by engine/tools/market_view_golden.py. "
            "The browser market workbench is live-search only; this fixture "
            "pins the shared cached quote view."
        ),
        "stamp": STAMP,
        "seed": {
            "items": ITEMS,
            "quotes": QUOTES,
            "details": [
                {"region": region, "id": ident, "payload": payload}
                for region, ident, payload in DETAILS
            ],
            "vendor": list(VENDOR),
            "saved_region": "NA",
        },
        "browser": browser_views(),
        "views": views,
        "malformed": {
            "region": MALFORMED[0],
            "id": MALFORMED[1],
            "payload": MALFORMED[2],
            "python_error": python_error,
            "python_eu_rows": python_eu_rows,
        },
    }
    target = ROOT / "engine/crates/vision-planners/tests/fixtures/market-view-golden.json"
    target.parent.mkdir(parents=True, exist_ok=True)
    target.write_text(json.dumps(fixture, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    print(f"wrote {target.relative_to(ROOT)}")


if __name__ == "__main__":
    main()

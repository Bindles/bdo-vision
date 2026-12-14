"""Generate the P3 Rust parity fixture from the shipped Python planner.

The database is a temporary copy: no profile, loot history or market cache is
read or written. Golden values come from the production modules, not from the
Rust port.
"""
import json
import sqlite3
import sys
import tempfile
from contextlib import closing
from pathlib import Path
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "desktop"))

from activity_data import grind_session_detail, timer_earnings  # noqa: E402
from craft_economy import validate_model  # noqa: E402
from craft_panel_contract import validate_reply  # noqa: E402
from cp_planner import calculate, target_plan  # noqa: E402
from gear_store import validate as validate_gear  # noqa: E402
from price_book import PriceBook  # noqa: E402
from workerman import model_job, normalize  # noqa: E402

STAMP = "2026-01-01T00:00:00+00:00"
QUOTES = [
    (7003, "Potato", 2000, 1),
    (9701, "Clear Liquid Reagent", 12000, 2),
    (9501, "Milk", 10000, 1),
    (9001, "Stonetail Fodder", 4000000, 4),
    (9502, "Beer", 500, 1),
]
VENDOR = (9502, "Beer", 500, STAMP, "https://bdocodex.com/us/item/9502/")
DETAILS = {
    7003: {"id": 7003, "name": "Potato", "price": 2000, "stock": 4567, "daily_volume": 1234},
}
LOOT = [
    (1, "1970-01-01T00:16:40+00:00", "Potato", 3, "Grind", "s1", "Drop"),
    (2, "1970-01-01T00:16:50+00:00", "Clear Liquid Reagent", 2, "Craft", "s1", "Crafted"),
    (3, "1970-01-01T00:17:00+00:00", "Potato", 5, "Grind", "s1", "Rare drop"),
    (4, "1970-01-01T00:17:10+00:00", "Mystery Dust", 1, "Grind", "s1", "Drop"),
    (5, "1970-01-01T00:17:40+00:00", "Potato", 100, "Grind", "s1", "Drop"),
]
SESSION = ("s1", 900.0, 100.0, "Evening grind", "Grinding", "", '["Potato"]', None, "{}")
JOB = {
    "id": "131",
    "name": "Farm · Potato",
    "town": "Velia",
    "connectionCp": 2,
    "distance": 180,
    "workload": 200,
    "samples": 110,
    "outputs": [{"id": "7003", "name": "Potato", "quantity": 16.5, "giant": 27.2}],
}
CP_STATE = {
    "cp": 490,
    "percent": 19.26,
    "target": 492,
    "counts": {"catalyst": 750000},
    "delay": 3,
    "ramp": 10,
    "utilization": 50,
    "setup": 100000,
}


def build_database(path):
    with closing(sqlite3.connect(path)) as db, db:
        db.executescript(
            """
            CREATE TABLE market_quotes (region TEXT NOT NULL, item TEXT NOT NULL, unit_price INTEGER NOT NULL, updated_at TEXT NOT NULL, PRIMARY KEY(region,item));
            CREATE TABLE market_context (id INTEGER PRIMARY KEY CHECK(id=1), region TEXT NOT NULL);
            INSERT INTO market_context VALUES (1,'NA');
            CREATE TABLE market_items (region TEXT NOT NULL, id INTEGER NOT NULL, name TEXT NOT NULL, category INTEGER, PRIMARY KEY(region,id));
            CREATE TABLE market_quote_details (region TEXT NOT NULL, id INTEGER NOT NULL, payload TEXT NOT NULL, PRIMARY KEY(region,id));
            CREATE TABLE vendor_quotes (id INTEGER PRIMARY KEY,name TEXT NOT NULL,unit_price INTEGER NOT NULL,updated_at TEXT NOT NULL,source_url TEXT NOT NULL);
            CREATE TABLE vendor_checks (id INTEGER PRIMARY KEY,checked_at REAL NOT NULL);
            CREATE TABLE loot (id INTEGER PRIMARY KEY, recorded_at TEXT NOT NULL, item TEXT NOT NULL, quantity INTEGER NOT NULL, source TEXT NOT NULL, session TEXT NOT NULL, kind TEXT NOT NULL);
            CREATE TABLE capture_spans (started_at REAL NOT NULL, ended_at REAL NOT NULL);
            CREATE TABLE insight_sessions (id TEXT PRIMARY KEY, created_at REAL NOT NULL, active_seconds REAL NOT NULL, label TEXT NOT NULL DEFAULT '', activity TEXT NOT NULL DEFAULT 'Other', recipe TEXT NOT NULL DEFAULT '', targets TEXT NOT NULL DEFAULT '[]', ended_at REAL, price_snapshot TEXT NOT NULL DEFAULT '{}');
            CREATE TABLE insight_members (session TEXT NOT NULL, loot_id INTEGER NOT NULL, PRIMARY KEY(session,loot_id));
            CREATE TABLE grind_details (session TEXT PRIMARY KEY, spot TEXT NOT NULL, goal INTEGER NOT NULL);
            """
        )
        db.executemany(
            "INSERT INTO market_quotes VALUES ('NA',?,?,?)",
            [(name, price, STAMP) for _, name, price, _ in QUOTES],
        )
        db.executemany(
            "INSERT INTO market_items VALUES ('NA',?,?,?)",
            [(ident, name, category) for ident, name, _, category in QUOTES],
        )
        for ident, payload in DETAILS.items():
            db.execute(
                "INSERT INTO market_quote_details VALUES ('NA',?,?)",
                (ident, json.dumps(payload)),
            )
        db.execute("INSERT INTO vendor_quotes VALUES (?,?,?,?,?)", VENDOR)
        db.executemany(
            "INSERT INTO loot VALUES (?,?,?,?,?,?,?)",
            [
                (ident, at, item, quantity, source, session, kind)
                for ident, at, item, quantity, source, session, kind in LOOT
            ],
        )
        db.execute("INSERT INTO capture_spans VALUES (1000,1050)")
        db.execute("INSERT INTO insight_sessions VALUES (?,?,?,?,?,?,?,?,?)", SESSION)
        db.executemany(
            "INSERT INTO insight_members VALUES ('s1',?)", [(row[0],) for row in LOOT]
        )
        db.execute("INSERT INTO grind_details VALUES ('s1','Gyfin Underground',20)")


def craft_fixture():
    recipes = json.loads((ROOT / "desktop/assets/recipes.json").read_text(encoding="utf-8"))
    spec = json.loads((ROOT / "desktop/assets/crafting-data.json").read_text(encoding="utf-8"))
    recipe = next(r for r in recipes if any("groupId" in m for m in r["mats"]))
    materials = []
    for slot in recipe["mats"]:
        if slot.get("groupId"):
            options = spec["groups"][str(slot["groupId"])]
            choice = options[min(1, len(options) - 1)]
            qty = -(-slot["required"] // choice["value"])
            name = spec["items"][str(choice["itemId"])]["name"]
            materials.append({"itemId": choice["itemId"], "name": name, "qty": qty})
        else:
            name = spec["items"][str(slot["itemId"])]["name"]
            materials.append({"itemId": slot["itemId"], "name": name, "qty": slot["qty"]})
    model = {
        "recipe_id": recipe["id"],
        "region": "na",
        "yield": 2.5,
        "retention": 84.5,
        "extra": 1200,
        "materials": materials,
        "cost_basis": "recursive_plan",
        "input_cost_per_batch": 12345.5,
    }
    rows = [
        {"id": 4901, "name": spec["items"]["4901"]["name"], "ratio": 3, "quantity": 9, "leftover": 0},
        {"id": 5001, "name": spec["items"]["5001"]["name"], "ratio": 0.5, "quantity": 1.5, "leftover": 2},
    ]
    reply = {
        "recipe": recipe["id"],
        "batches": 3,
        "maxCrafts": 9,
        "seconds": 27.0,
        "output": 7.5,
        "gross": 15000,
        "profit": 4000,
        "perHour": 533333.3333333334,
        "peak": 8000,
        "rows": rows,
        "fits": True,
        "name": "Golden model",
        "note": "Pinned",
    }
    return {
        "recipe": recipe["id"],
        "materials": materials,
        "model_body": model,
        "model": validate_model(model),
        "reply_body": reply,
        "reply": validate_reply(reply, recipe["id"]),
    }


def gear_fixture():
    data = {
        "version": 1,
        "active": "a",
        "builds": [
            {
                "id": "a",
                "name": "A",
                "current": {"helmet": {"id": 11013, "name": "Giath's Helmet", "enhance": 5}},
                "target": {},
            }
        ],
    }
    validate_gear(data)
    bad = json.loads(json.dumps(data))
    bad["builds"][0]["current"]["helmet"]["enhance"] = 31
    try:
        validate_gear(bad)
        bad_ok = True
    except ValueError:
        bad_ok = False
    return {"backup": data, "valid": True, "enhance_31_valid": bad_ok}


def main():
    fixture = {"schema": 1, "stamp": STAMP, "quotes": QUOTES, "vendor": VENDOR, "details": DETAILS, "loot": LOOT, "session": SESSION}
    with tempfile.TemporaryDirectory() as folder:
        path = Path(folder, "history.sqlite3")
        build_database(path)
        book = PriceBook(path)
        prices = book.all()
        fixture["prices"] = prices
        with patch("activity_data.time.time", return_value=1200.0):
            fixture["timer_earnings"] = timer_earnings(
                path, prices, 0, 1100.0, 1000.0, None
            )
            fixture["timer_craft"] = timer_earnings(
                path, prices, 0, 1100.0, 1000.0, "craft"
            )
        with patch("grind_ui.time.time", return_value=1200.0):
            fixture["grind_session"] = grind_session_detail(path, prices, "s1")
        completed = (
            "s2",
            900.0,
            100.0,
            "Completed grind",
            "Grinding",
            "",
            '["Potato"]',
            1050.0,
            json.dumps(prices),
        )
        with closing(sqlite3.connect(path)) as db, db:
            db.execute(
                "INSERT INTO insight_sessions VALUES (?,?,?,?,?,?,?,?,?)", completed
            )
            db.executemany(
                "INSERT INTO insight_members VALUES ('s2',?)", [(1,), (2,), (3,)]
            )
        fixture["completed_session"] = list(completed)
        with patch("grind_ui.time.time", return_value=1200.0):
            fixture["grind_completed"] = grind_session_detail(path, prices, "s2")
    fixture["craft"] = craft_fixture()
    fixture["gear"] = gear_fixture()
    report = calculate(CP_STATE, prices)
    fixture["cp"] = {
        "state": CP_STATE,
        "report": report,
        "target_plan": target_plan(report),
    }
    subset = {name: prices[name] for name in ("Potato", "Stonetail Fodder")}
    incomplete = {**CP_STATE, "counts": {"catalyst": 750000}}
    fixture["cp_incomplete"] = {
        "state": incomplete,
        "quotes": list(subset),
        "report": calculate(incomplete, subset),
    }
    ineligible = calculate({**CP_STATE, "target": 491}, prices)
    fixture["workerman_ineligible"] = model_job(JOB, ineligible, prices)
    unpriced = {name: quote for name, quote in prices.items() if name != "Potato"}
    fixture["workerman_unpriced"] = model_job(JOB, report, unpriced)
    fixture["workerman"] = {
        "job": JOB,
        "assumptions": {"operatingCost": 10000},
        "model": model_job(JOB, report, prices, {"operatingCost": 10000}),
    }
    raw_reference = {
        "nodes_links.json": {
            "town": {"is_base_town": True, "link_list": ["a"]},
            "a": {"link_list": ["zone"], "need_exploration_point": 7},
            "zone": {},
        },
        "regioninfo.json": {
            "r": {"key": "t1", "npcWorkerCharacterKey": 1, "waypoint": "town"}
        },
        "distances_tk2pzk.json": {"t1": [["zone", 123.5]]},
        "plantzone.json": {"zone": {"parent": 10}},
        "manual/plantzone_drops.json": {
            "zone": {
                "unlucky": {"7003": 16.5, "7004": 0},
                "unlucky_gi": {"7003": 27.2},
                "workload": 200,
                "rolls": 12,
            }
        },
        "loc.json": {
            "en": {
                "node": {"10": "Farm Node", "town": "Velia"},
                "item": {"7003": "Potato"},
            }
        },
    }
    fixture["workerman"]["raw"] = raw_reference
    fixture["workerman"]["normalized"] = normalize(
        raw_reference, "a" * 40, now=1700000000.0
    )
    target = ROOT / "engine/crates/vision-planners/tests/fixtures/p3-golden.json"
    target.parent.mkdir(parents=True, exist_ok=True)
    target.write_text(json.dumps(fixture, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    print(target)


if __name__ == "__main__":
    main()

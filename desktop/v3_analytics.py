"""Fast, dependency-free analytics for the BDO Vision 3.0 command center.

The ledger is the existing ``loot`` table. Everything here is read-only and
aggregated in SQLite. :func:`ensure_indexes` is the only schema operation: it
creates the two indexes the queries use and removes the three old narrow
indexes they replace. Missing tables and legacy ledgers without a ``kind``
column degrade to zeroes, never to invented loot.
"""

from __future__ import annotations

import copy
import sqlite3
import time
from datetime import date, datetime, timedelta

__all__ = [
    "ensure_indexes",
    "daily_series",
    "current_streak",
    "best_streak",
    "streak_summary",
    "top_items",
    "hourly_units",
    "recent_sessions",
    "overview",
    "clear_cache",
]

_RARE = ("Rare drop", "Rare craft")
_CRAFT = ("Crafted", "Rare craft")
_CACHE_TTL = 10.0
_CACHE: dict[tuple, tuple[float, dict]] = {}


def clear_cache() -> None:
    """Drop the tiny overview cache (tests and explicit refreshes use this)."""
    _CACHE.clear()


def _today(value=None) -> date:
    if value is None:
        return date.today()
    if isinstance(value, datetime):
        return value.date()
    if isinstance(value, date):
        return value
    text = str(value).strip()[:10]
    try:
        return date.fromisoformat(text)
    except ValueError as exc:
        raise ValueError("today must be a YYYY-MM-DD date") from exc


def _has_table(db: sqlite3.Connection, name: str) -> bool:
    try:
        return db.execute(
            "SELECT 1 FROM sqlite_master WHERE type='table' AND name=?",
            (name,),
        ).fetchone() is not None
    except sqlite3.Error:
        return False


def _columns(db: sqlite3.Connection, table: str) -> set[str]:
    try:
        return {row[1] for row in db.execute(f'PRAGMA table_info("{table}")')}
    except sqlite3.Error:
        return set()


def _index_columns(db: sqlite3.Connection, name: str) -> tuple[str, ...]:
    try:
        return tuple(row[2] for row in db.execute(f'PRAGMA index_info("{name}")'))
    except sqlite3.Error:
        return ()


def ensure_indexes(db: sqlite3.Connection) -> None:
    """Create the two loot indexes the command center uses and drop old ones.

    The covering index serves the day series, top items, hourly bins and
    lifetime total without table lookups. It supersedes the old single-column
    ``recorded_at`` index. The old ``item`` and ``kind`` indexes were never used
    by a query, so they only added startup and disk cost. A separate
    session index is created when the insights table supports it.

    Callers may run this against the protected profile. Tables that do not exist
    yet are skipped.
    """
    if not _has_table(db, "loot"):
        return
    columns = _columns(db, "loot")
    if "recorded_at" in columns:
        # The streak scan groups by local day. An expression index lets SQLite
        # answer DISTINCT day without sorting the complete ledger each time.
        db.execute(
            "CREATE INDEX IF NOT EXISTS v3_loot_day "
            "ON loot(substr(recorded_at,1,10))"
        )
    cover = [name for name in ("recorded_at", "item", "quantity", "kind") if name in columns]
    if cover:
        db.execute(
            "CREATE INDEX IF NOT EXISTS v3_loot_cover ON loot(" + ",".join(cover) + ")"
        )
    if "recorded_at" in cover and _index_columns(db, "v3_loot_cover") == tuple(cover):
        # These names are leftovers from the 3.0.0 index set. Removing an index
        # does not change loot or any other table. The covering index answers
        # every range query that used the narrow date index. The shape check
        # prevents a foreign or partial index with the same name from causing
        # the usable old indexes to be removed.
        for stale in ("v3_loot_recorded_at", "v3_loot_item", "v3_loot_kind"):
            db.execute(f"DROP INDEX IF EXISTS {stale}")
    if _has_table(db, "insight_members") and "session" in _columns(db, "insight_members"):
        db.execute(
            "CREATE INDEX IF NOT EXISTS v3_insight_members_session "
            "ON insight_members(session)"
        )
    db.commit()


def _window(days: int, today: date) -> tuple[date, date]:
    if days < 1:
        raise ValueError("days must be at least 1")
    return today - timedelta(days=days - 1), today


def _series_map(
    db: sqlite3.Connection, start: date, end: date
) -> dict[str, dict]:
    """One aggregate query for a date range, keyed by YYYY-MM-DD."""
    if not _has_table(db, "loot"):
        return {}
    columns = _columns(db, "loot")
    if not {"recorded_at", "quantity"} <= columns:
        return {}
    rare = (
        "COALESCE(SUM(CASE WHEN kind IN (?,?) THEN quantity ELSE 0 END),0)"
        if "kind" in columns
        else "0"
    )
    crafted = (
        "COALESCE(SUM(CASE WHEN kind IN (?,?) THEN quantity ELSE 0 END),0)"
        if "kind" in columns
        else "0"
    )
    params: list = []
    if "kind" in columns:
        params.extend([*_RARE, *_CRAFT])
    params.extend([start.isoformat(), (end + timedelta(days=1)).isoformat()])
    sql = f"""
        SELECT substr(recorded_at,1,10) AS day,
               COALESCE(SUM(quantity),0) AS units,
               COUNT(*) AS events,
               {rare} AS rare,
               {crafted} AS crafted
        FROM loot
        WHERE recorded_at >= ? AND recorded_at < ?
        GROUP BY day
        ORDER BY day
    """
    result = {}
    for day, units, events, rare_units, crafted_units in db.execute(sql, params):
        result[str(day)] = {
            "date": str(day),
            "units": int(units or 0),
            "events": int(events or 0),
            "rare": int(rare_units or 0),
            "crafted": int(crafted_units or 0),
        }
    return result


def daily_series(
    db: sqlite3.Connection, days: int = 30, today=None
) -> list[dict]:
    """Ascending daily totals for the window ending today, zero-filled."""
    end = _today(today)
    start, end = _window(int(days), end)
    found = _series_map(db, start, end)
    result = []
    day = start
    while day <= end:
        key = day.isoformat()
        result.append(
            found.get(
                key,
                {"date": key, "units": 0, "events": 0, "rare": 0, "crafted": 0},
            )
        )
        day += timedelta(days=1)
    return result


def _active_days(db: sqlite3.Connection, before: date | None = None) -> set[date]:
    if not _has_table(db, "loot"):
        return set()
    columns = _columns(db, "loot")
    if not {"recorded_at", "quantity"} <= columns:
        return set()
    # Accepted ledger rows always have quantity >= 1 (LootLedger.add rejects
    # zero). A filtered query cannot use the day expression index as a covering
    # index, so read the tiny distinct-day set from the index and apply the
    # date bound in Python. The result is usually a few hundred rows, not the
    # complete ledger.
    days: set[date] = set()
    try:
        rows = db.execute("SELECT DISTINCT substr(recorded_at,1,10) FROM loot")
    except sqlite3.Error:
        return days
    for (text,) in rows:
        try:
            day = date.fromisoformat(str(text)[:10])
        except ValueError:
            continue
        if before is None or day < before:
            days.add(day)
    return days


def streak_summary(db: sqlite3.Connection, today=None) -> tuple[int, int]:
    """Return (current, best) from one distinct-day scan.

    The command center needs both values together. Reading distinct local dates
    once keeps a cold overview to a single pass over the ledger's day index.
    """
    end = _today(today)
    active = sorted(_active_days(db, before=end + timedelta(days=1)))
    if not active:
        return 0, 0
    best = run = 0
    previous = None
    for day in active:
        run = run + 1 if previous is not None and day == previous + timedelta(days=1) else 1
        best = max(best, run)
        previous = day
    cursor = end if end in active else end - timedelta(days=1)
    current = 0
    while cursor in active:
        current += 1
        cursor -= timedelta(days=1)
    return current, best


def current_streak(db: sqlite3.Connection, today=None) -> int:
    """Consecutive active days ending today, or yesterday before today's first drop."""
    return streak_summary(db, today)[0]


def best_streak(db: sqlite3.Connection) -> int:
    """Longest run of consecutive active local days in the profile."""
    return streak_summary(db)[1]


def top_items(
    db: sqlite3.Connection, days: int = 7, limit: int = 5, today=None
) -> list[dict]:
    """Most-captured items in the window, SQL-grouped by canonical ledger name."""
    if limit < 1:
        return []
    end = _today(today)
    start, end = _window(int(days), end)
    if not _has_table(db, "loot"):
        return []
    columns = _columns(db, "loot")
    if not {"recorded_at", "item", "quantity"} <= columns:
        return []
    rows = db.execute(
        """
        SELECT item, COALESCE(SUM(quantity),0) AS units, COUNT(*) AS events
        FROM loot
        WHERE recorded_at >= ? AND recorded_at < ?
        GROUP BY item
        ORDER BY units DESC, item
        LIMIT ?
        """,
        (start.isoformat(), (end + timedelta(days=1)).isoformat(), int(limit)),
    )
    return [
        {"item": str(item), "quantity": int(units or 0), "events": int(events or 0)}
        for item, units, events in rows
    ]


def hourly_units(
    db: sqlite3.Connection, days: int = 7, today=None
) -> list[int]:
    """Captured units by local wall-clock hour, parsed defensively."""
    end = _today(today)
    start, end = _window(int(days), end)
    values = [0] * 24
    if not _has_table(db, "loot"):
        return values
    columns = _columns(db, "loot")
    if not {"recorded_at", "quantity"} <= columns:
        return values
    rows = db.execute(
        "SELECT substr(recorded_at,12,2), SUM(quantity) FROM loot "
        "WHERE recorded_at >= ? AND recorded_at < ? "
        "AND length(recorded_at) >= 13 AND substr(recorded_at,11,1) = 'T' "
        "GROUP BY substr(recorded_at,12,2)",
        (start.isoformat(), (end + timedelta(days=1)).isoformat()),
    )
    for hour_text, quantity in rows:
        try:
            hour = int(hour_text)
        except (TypeError, ValueError):
            continue
        if 0 <= hour < 24:
            values[hour] += int(quantity or 0)
    return values


def recent_sessions(
    db: sqlite3.Connection,
    limit: int = 5,
    *,
    live_id: str | None = None,
    live_seconds: float | None = None,
) -> list[dict]:
    """Lightweight recent grind sessions for a dashboard.

    This deliberately does not load session rows, value items, read prices or
    build pulses. The Command Center shows only the spot, duration and units.
    A live session uses the caller's current clock value because the stored
    ``active_seconds`` is persisted less often than the dashboard refresh.
    """
    try:
        limit = min(20, max(1, int(limit)))
    except (TypeError, ValueError):
        return []
    if not (
        _has_table(db, "insight_sessions")
        and _has_table(db, "insight_members")
        and _has_table(db, "loot")
    ):
        return []
    session_columns = _columns(db, "insight_sessions")
    member_columns = _columns(db, "insight_members")
    loot_columns = _columns(db, "loot")
    if not {"id", "created_at", "active_seconds"} <= session_columns:
        return []
    if not {"session", "loot_id"} <= member_columns or "quantity" not in loot_columns:
        return []
    activity = (
        "s.activity IN ('Grinding','Treasure hunt')"
        if "activity" in session_columns
        else "1=1"
    )
    ended = "s.ended_at" if "ended_at" in session_columns else "NULL"
    label = "s.label" if "label" in session_columns else "NULL"
    spot = "NULL"
    join = ""
    if _has_table(db, "grind_details"):
        detail_columns = _columns(db, "grind_details")
        if {"session", "spot"} <= detail_columns:
            join = "LEFT JOIN grind_details d ON d.session=s.id"
            spot = "d.spot"
    if spot != "NULL" and label != "NULL":
        spot = f"COALESCE({spot}, {label})"
    elif spot == "NULL":
        spot = label
    sql = f"""
        SELECT s.id, s.active_seconds, {ended} AS ended_at, {spot} AS spot,
               COALESCE(SUM(l.quantity),0) AS units
        FROM insight_sessions s
        {join}
        LEFT JOIN insight_members m ON m.session=s.id
        LEFT JOIN loot l ON l.id=m.loot_id
        WHERE {activity}
        GROUP BY s.id
        ORDER BY s.created_at DESC
        LIMIT ?
    """
    try:
        rows = db.execute(sql, (limit,)).fetchall()
    except sqlite3.Error:
        return []
    result = []
    for ident, seconds, ended_at, place, units in rows:
        observed = seconds or 0
        if live_id is not None and ident == live_id and live_seconds is not None:
            try:
                observed = max(0.0, float(live_seconds))
            except (TypeError, ValueError):
                pass
        result.append(
            {
                "id": str(ident),
                "observed_seconds": float(observed),
                "spot": str(place or ""),
                "units": int(units or 0),
                "ended_at": ended_at,
            }
        )
    return result


def _lifetime_units(db: sqlite3.Connection) -> int:
    if not _has_table(db, "loot") or "quantity" not in _columns(db, "loot"):
        return 0
    row = db.execute("SELECT COALESCE(SUM(quantity),0) FROM loot").fetchone()
    return int(row[0] or 0) if row else 0


def _fingerprint(db: sqlite3.Connection) -> tuple:
    """Cheap invalidation signal: other-connection version + this connection's writes."""
    try:
        version = int(db.execute("PRAGMA data_version").fetchone()[0])
    except (sqlite3.Error, TypeError, IndexError):
        version = 0
    return (version, int(getattr(db, "total_changes", 0)), _has_table(db, "loot"))


def overview(db: sqlite3.Connection, days: int = 7, today=None) -> dict:
    """JSON-safe command-center snapshot with a tiny revision-aware cache."""
    end = _today(today)
    days = int(days)
    if days < 1:
        raise ValueError("days must be at least 1")
    now = time.monotonic()
    key = (id(db), days, end.isoformat(), _fingerprint(db))
    cached = _CACHE.get(key)
    if cached and now - cached[0] < _CACHE_TTL:
        return copy.deepcopy(cached[1])

    span_start = end - timedelta(days=max(14, days * 2) - 1)
    span = _series_map(db, span_start, end)
    day = span_start
    ordered = []
    while day <= end:
        text = day.isoformat()
        ordered.append(
            span.get(
                text,
                {"date": text, "units": 0, "events": 0, "rare": 0, "crafted": 0},
            )
        )
        day += timedelta(days=1)

    week_start, _ = _window(days, end)
    previous_end = week_start - timedelta(days=1)
    previous_start = previous_end - timedelta(days=days - 1)
    window = [row for row in ordered if week_start <= date.fromisoformat(row["date"]) <= end]
    previous = [
        row
        for row in ordered
        if previous_start <= date.fromisoformat(row["date"]) <= previous_end
    ]
    week_units = sum(row["units"] for row in window)
    previous_units = sum(row["units"] for row in previous)
    active_days = sum(1 for row in window if row["units"] > 0)
    best = max((row for row in window if row["units"] > 0), key=lambda row: (row["units"], row["date"]), default=None)

    current, best_streak_value = streak_summary(db, end)
    result = {
        "today_units": int(span.get(end.isoformat(), {}).get("units", 0)),
        "week_units": int(week_units),
        "previous_week_units": int(previous_units),
        "week_delta": (
            (week_units - previous_units) / previous_units
            if previous_units > 0
            else None
        ),
        "active_days": int(active_days),
        "average_per_active_day": (
            round(week_units / active_days, 3) if active_days else 0.0
        ),
        "current_streak": int(current),
        "best_streak": int(best_streak_value),
        "best_day": (
            {"date": best["date"], "units": int(best["units"])} if best else None
        ),
        "top_items": top_items(db, days, 5, end),
        "hourly": hourly_units(db, days, end),
        "lifetime_units": _lifetime_units(db),
        "series": copy.deepcopy(ordered[-14:]),
    }
    _CACHE[key] = (now, result)
    if len(_CACHE) > 64:
        cutoff = now - _CACHE_TTL
        for stale in [cache_key for cache_key, (stamp, _) in _CACHE.items() if stamp < cutoff]:
            _CACHE.pop(stale, None)
    return copy.deepcopy(result)

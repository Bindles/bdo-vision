"""Private, read-only weekly recaps for BDO Vision 3.0.

The report is built from accepted ledger rows only. It never captures the game,
opens a profile, includes a filesystem path, or uploads anything. Optional timed
sessions are read when the existing Insights tables are present.
"""
import html
import json
import os
import re
import sqlite3
from datetime import date, datetime, timedelta
from pathlib import Path

import v3_analytics as analytics
from storage import atomic_write_text

REPORT_VERSION = '3.0'
PRIVACY = 'Aggregated accepted loot only; no captures, paths or uploads.'
_PATH_WINDOWS = re.compile(r'(?i)(?:\b[A-Za-z]:[\\/][^\s|<>]*|\\\\[A-Za-z0-9._$-]+\\[^\s|<>]*)')
_PATH_POSIX = re.compile(r'(?i)(?<![\w])(?:/(?:Users|home|root|mnt|media|opt|var|tmp|etc|usr|srv)/[^\s|<>]*|/(?:[A-Za-z0-9._-]+/)+[A-Za-z0-9._-]+|~[\\/][^\s|<>]*)')
_CONTROL = re.compile(r'[\x00-\x1f\x7f]')


def _as_date(value):
    if value is None:
        return date.today()
    if isinstance(value, datetime):
        return value.date()
    if isinstance(value, date):
        return value
    try:
        return date.fromisoformat(str(value).strip()[:10])
    except ValueError as exc:
        raise ValueError('today must be an ISO date, for example 2026-11-07') from exc


def _positive_days(value):
    if isinstance(value, bool) or not isinstance(value, int) or value < 1:
        raise ValueError('days must be a whole number of at least 1')
    return value


def _clean(value):
    """Remove control characters and any profile-like path from user text."""
    text = _CONTROL.sub(' ', str(value or ''))
    text = _PATH_WINDOWS.sub('[redacted]', text)
    text = _PATH_POSIX.sub('[redacted]', text)
    return ' '.join(text.split())


def _md(value):
    """Escape user text for a Markdown table: no raw HTML and no cell breaks."""
    return html.escape(_clean(value), quote=False).replace('|', '\\|')


def _table_columns(db, table):
    try:
        return {row[1] for row in db.execute('PRAGMA table_info(' + table + ')')}
    except sqlite3.DatabaseError:
        return set()


def _has_table(db, table):
    try:
        return bool(db.execute("SELECT 1 FROM sqlite_master WHERE type='table' AND name=?", (table,)).fetchone())
    except sqlite3.DatabaseError:
        return False


def _aggregate(db, start, end):
    """Units/events/rare/crafted/active days for [start, end)."""
    if not _has_table(db, 'loot'):
        return (0, 0, 0, 0, 0)
    columns = _table_columns(db, 'loot')
    if not {'recorded_at', 'item', 'quantity'} <= columns:
        return (0, 0, 0, 0, 0)
    kind = 'kind' in columns
    rare = "SUM(CASE WHEN kind IN ('Rare drop','Rare craft') THEN quantity ELSE 0 END)" if kind else '0'
    crafted = "SUM(CASE WHEN kind IN ('Crafted','Rare craft') THEN quantity ELSE 0 END)" if kind else '0'
    try:
        row = db.execute(
            'SELECT COALESCE(SUM(quantity),0),COUNT(*),COALESCE(' + rare + ',0),COALESCE(' + crafted + ',0),'
            'COUNT(DISTINCT substr(recorded_at,1,10)) FROM loot WHERE recorded_at>=? AND recorded_at<?',
            (start, end)).fetchone()
    except sqlite3.DatabaseError:
        return (0, 0, 0, 0, 0)
    return tuple(int(value or 0) for value in row)


def _top_items(db, days, limit=10, today=None):
    return [{'item': _clean(item.get('item')) or '(unnamed item)',
             'quantity': int(item.get('quantity', 0)), 'events': int(item.get('events', 0))}
            for item in analytics.top_items(db, days, max(1, int(limit)), today)]


def _goals(preferences):
    source = preferences if isinstance(preferences, dict) else {}
    nested = source.get('platform_preferences')
    if isinstance(nested, dict):
        source = {**source, **nested}

    def value(*names):
        for name in names:
            raw = source.get(name)
            if isinstance(raw, bool) or not isinstance(raw, (int, float)):
                continue
            return max(0, int(raw))
        return 0

    return {'daily_units': value('daily_goal', 'daily_units'),
            'weekly_units': value('weekly_goal', 'weekly_units'),
            'silver': value('silver_goal', 'grind_silver_goal')}


def _timestamp(value):
    if isinstance(value, datetime):
        return value.timestamp(), value
    if isinstance(value, (int, float)):
        return float(value), datetime.fromtimestamp(float(value))
    try:
        text = str(value).strip()
        parsed = datetime.fromisoformat(text.replace('Z', '+00:00'))
        return parsed.timestamp(), parsed
    except (TypeError, ValueError, OverflowError):
        return None


def _session_units(db, session_id):
    if not (_has_table(db, 'insight_members') and _has_table(db, 'loot')):
        return 0
    try:
        row = db.execute(
            'SELECT COALESCE(SUM(l.quantity),0) FROM insight_members m JOIN loot l ON l.id=m.loot_id WHERE m.session=?',
            (session_id,)).fetchone()
        return int(row[0] or 0)
    except sqlite3.DatabaseError:
        return 0


def _sessions(db, start, end):
    if not _has_table(db, 'insight_sessions'):
        return []
    columns = _table_columns(db, 'insight_sessions')
    if not {'id', 'created_at'} <= columns:
        return []
    select = ['id', 'created_at']
    for name in ('active_seconds', 'label', 'activity', 'ended_at'):
        select.append(name if name in columns else 'NULL AS ' + name)
    try:
        rows = db.execute('SELECT ' + ','.join(select) + ' FROM insight_sessions').fetchall()
    except sqlite3.DatabaseError:
        return []
    parsed = []
    for row in rows:
        stamp = _timestamp(row[1])
        if stamp is None:
            continue
        when = stamp[1]
        try:
            day = when.date()
        except (AttributeError, ValueError):
            continue
        if start <= day <= end:
            parsed.append((when, row))
    parsed.sort(key=lambda item: item[0], reverse=True)
    summaries = []
    for when, row in parsed[:8]:
        label = _clean(row[3]) or 'Session'
        activity = _clean(row[4]) or 'Other'
        try:
            observed = max(0, int(round(float(row[2] or 0))))
        except (TypeError, ValueError):
            observed = 0
        summaries.append({'label': label, 'activity': activity, 'observed_seconds': observed,
                          'units': _session_units(db, row[0]),
                          'state': 'running' if row[5] is None else 'finished'})
    return summaries


def build_report(db, *, days=7, today=None, preferences=None, generated_at=None):
    """Build a JSON-safe recap without writing to the database."""
    days = _positive_days(days)
    end_day = _as_date(today)
    start_day = end_day - timedelta(days=days - 1)
    start = start_day.isoformat()
    end = (end_day + timedelta(days=1)).isoformat()
    previous_start = (start_day - timedelta(days=days)).isoformat()
    previous_end = start
    units, events, rare, crafted, active_days = _aggregate(db, start, end)
    previous_units = _aggregate(db, previous_start, previous_end)[0]
    if generated_at is None:
        generated = datetime.now().astimezone().isoformat(timespec='seconds')
    elif isinstance(generated_at, (datetime, date)):
        generated = generated_at.isoformat()
    else:
        generated = str(generated_at)
    return {
        'version': REPORT_VERSION,
        'generated_at': generated,
        'range': {'start': start, 'end': end_day.isoformat(), 'days': days},
        'totals': {'units': units, 'events': events, 'rare': rare, 'crafted': crafted, 'active_days': active_days},
        'comparison': {'previous_units': previous_units, 'delta': units - previous_units},
        'streak': dict(zip(('current', 'best'), analytics.streak_summary(db, end_day))),
        'goals': _goals(preferences),
        'top_items': _top_items(db, days, 10, end_day),
        'daily': analytics.daily_series(db, days, end_day),
        'sessions': _sessions(db, start_day, end_day),
        'privacy': PRIVACY,
    }


def _number(value):
    return f'{int(value or 0):,}'


def render_markdown(report):
    """Render the report with fixed sections and escaped user text."""
    date_range = report.get('range') or {}
    totals = report.get('totals') or {}
    comparison = report.get('comparison') or {}
    goals = report.get('goals') or {}
    lines = [
        '# BDO Vision 3.0 — Weekly recap',
        '',
        '**Range:** ' + _md(date_range.get('start', '—')) + ' → ' + _md(date_range.get('end', '—')) + ' · ' + _number(date_range.get('days')) + ' days  ',
        '**Generated:** ' + _md(report.get('generated_at', '—')),
        '',
        '## Totals',
        '',
        '| Metric | Value |',
        '| --- | ---: |',
        '| Recorded units | ' + _number(totals.get('units')) + ' |',
        '| Accepted events | ' + _number(totals.get('events')) + ' |',
        '| Rare units | ' + _number(totals.get('rare')) + ' |',
        '| Crafted units | ' + _number(totals.get('crafted')) + ' |',
        '| Active days | ' + _number(totals.get('active_days')) + ' |',
        '| Previous period units | ' + _number(comparison.get('previous_units')) + ' |',
        '| Change | ' + ('+' if int(comparison.get('delta') or 0) > 0 else '') + _number(comparison.get('delta')) + ' |',
        '| Current / best streak | ' + _number((report.get('streak') or {}).get('current')) + ' / ' + _number((report.get('streak') or {}).get('best')) + ' days |',
        '',
    ]
    lines.extend(['## Top items', ''])
    items = report.get('top_items') or []
    if items:
        lines.extend(['| Item | Units | Events |', '| --- | ---: | ---: |'])
        for item in items:
            lines.append('| ' + _md(item.get('item')) + ' | ' + _number(item.get('quantity')) + ' | ' + _number(item.get('events')) + ' |')
    else:
        lines.append('_No recorded items in this period._')
    lines.extend(['', '## Sessions', ''])
    sessions = report.get('sessions') or []
    if sessions:
        lines.extend(['| Session | Activity | Observed | Units | State |', '| --- | --- | ---: | ---: | --- |'])
        for session in sessions:
            lines.append('| ' + _md(session.get('label')) + ' | ' + _md(session.get('activity')) + ' | '
                         + _duration(session.get('observed_seconds')) + ' | ' + _number(session.get('units')) + ' | '
                         + _md(session.get('state')) + ' |')
    else:
        lines.append('_No timed sessions in this period._')
    lines.extend(['', '## Goals', '', '| Goal | Target |', '| --- | ---: |',
                  '| Daily recorded units | ' + _number(goals.get('daily_units')) + ' |',
                  '| Weekly recorded units | ' + _number(goals.get('weekly_units')) + ' |',
                  '| Recorded silver | ' + _number(goals.get('silver')) + ' |', '',
                  '> ' + PRIVACY, ''])
    return '\n'.join(lines)


def _duration(seconds):
    value = max(0, int(seconds or 0))
    return f'{value // 3600:02}:{value % 3600 // 60:02}:{value % 60:02}'


def render_json(report):
    return json.dumps(report, indent=2, ensure_ascii=False) + '\n'


def write_report(report, path, format='md'):
    """Write a UTF-8 report atomically; return the final path."""
    if format not in ('md', 'json'):
        raise ValueError("format must be 'md' or 'json'")
    path = Path(path)
    text = render_markdown(report) if format == 'md' else render_json(report)
    atomic_write_text(path, text)
    return path

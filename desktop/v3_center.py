"""The Vision 3.0 Command Center: one local surface for today, trends and health.

The page is deliberately an observer of the existing tracker. It does not
capture the screen, start OCR, drive the game, or upload anything. Analytics
come from SQLite aggregates; the reader timings come from the existing scan
loop. The weekly recap is an explicit local export.

The page is built lazily with the workspace and refreshed from the existing
Insights tick, so opening it adds no second polling loop.
"""
from __future__ import annotations

import time
import tkinter as tk
from pathlib import Path
from tkinter import filedialog, messagebox, ttk

from v3_analytics import overview, recent_sessions
from v3_performance import PerformanceMonitor
from v3_report import build_report, render_markdown, write_report

DAILY_DEFAULT = 1000
WEEKLY_DEFAULT = 7000


def compact_number(value, *, signed=False):
    """Compact display for counts and deltas; unknown never becomes a number."""
    if value is None:
        return "—"
    try:
        number = float(value)
    except (TypeError, ValueError):
        return "—"
    sign = "+" if signed and number > 0 else ""
    if abs(number) >= 1_000_000_000:
        return f"{sign}{number / 1_000_000_000:,.2f}B"
    if abs(number) >= 1_000_000:
        return f"{sign}{number / 1_000_000:,.2f}M"
    if abs(number) >= 10_000:
        return f"{sign}{number / 1_000:,.1f}K"
    return f"{sign}{number:,.0f}"


def duration_text(seconds):
    value = max(0, int(seconds or 0))
    return f"{value // 3600:02}:{value % 3600 // 60:02}:{value % 60:02}"


def _percent(value):
    return "—" if value is None else f"{value:+.1%}"


class _TrendCanvas:
    """A tiny dependency-free 14-day bar chart with a measured baseline."""

    def __init__(self, parent, colors, height=142):
        self.colors = colors
        self.canvas = tk.Canvas(parent, height=height, bg=colors["panel"], highlightthickness=0)
        self.canvas.pack(fill="x", pady=(2, 4))
        self.series = []
        self.canvas.bind("<Configure>", lambda _event: self.draw())

    def set_series(self, series):
        self.series = list(series or [])
        self.draw()

    def draw(self):
        canvas = self.canvas
        canvas.delete("all")
        c = self.colors
        width = max(320, canvas.winfo_width())
        height = max(120, canvas.winfo_height())
        if not self.series:
            canvas.create_text(width / 2, height / 2, text="No daily history yet", fill=c["muted"], font=("Segoe UI", 9))
            return
        values = [max(0, int(row.get("units", 0))) for row in self.series]
        maximum = max(values) or 1
        left, right, top, bottom = 10, width - 10, 20, height - 22
        plot_width = max(20, right - left)
        plot_height = max(10, bottom - top)
        for ratio in (0.25, 0.5, 0.75, 1.0):
            y = bottom - plot_height * ratio
            canvas.create_line(left, y, right, y, fill=c["panel2"])
            canvas.create_text(left - 5, y, text=compact_number(maximum * ratio), anchor="e", fill=c["muted"], font=("Segoe UI", 7))
        gap = 3
        bar_width = max(3, (plot_width - gap * (len(values) - 1)) / max(1, len(values)))
        for index, (row, value) in enumerate(zip(self.series, values)):
            x0 = left + index * (bar_width + gap)
            x1 = x0 + bar_width
            bar_height = 0 if maximum <= 0 else plot_height * value / maximum
            fill = c.get("teal", "#82e3da") if index == len(values) - 1 else c["violet"]
            if value:
                canvas.create_rectangle(x0, bottom - bar_height, x1, bottom, fill=fill, outline="")
            if index in (0, len(values) - 1) or index % 2 == 0:
                canvas.create_text((x0 + x1) / 2, bottom + 10, text=str(row.get("date", ""))[5:], fill=c["muted"], font=("Segoe UI", 7))
        canvas.create_text(left, 8, text="RECORDED UNITS · LAST 14 DAYS", anchor="w", fill=c["secondary"], font=("Segoe UI Semibold", 8))
        canvas.create_text(right, 8, text=f"peak {compact_number(maximum)}", anchor="e", fill=c["muted"], font=("Segoe UI", 7))


class _HourCanvas:
    """A compact 24-hour capture heat strip."""

    def __init__(self, parent, colors, height=78):
        self.colors = colors
        self.canvas = tk.Canvas(parent, height=height, bg=colors["panel2"], highlightthickness=0)
        self.canvas.pack(fill="x", pady=(2, 4))
        self.values = [0] * 24
        self.canvas.bind("<Configure>", lambda _event: self.draw())

    def set_values(self, values):
        self.values = list(values or [0] * 24)
        self.draw()

    def draw(self):
        canvas = self.canvas
        canvas.delete("all")
        c = self.colors
        width = max(280, canvas.winfo_width())
        height = max(64, canvas.winfo_height())
        left, right, top, bottom = 10, width - 10, 18, height - 17
        plot_width = max(20, right - left)
        maximum = max(self.values) or 1
        gap = 2
        bar_width = max(2, (plot_width - gap * 23) / 24)
        for index, value in enumerate(self.values):
            x0 = left + index * (bar_width + gap)
            x1 = x0 + bar_width
            bar_height = 0 if maximum <= 0 else (bottom - top) * value / maximum
            if value:
                canvas.create_rectangle(x0, bottom - bar_height, x1, bottom, fill=c.get("teal", "#82e3da"), outline="")
        for hour in (0, 6, 12, 18, 23):
            x = left + hour * (bar_width + gap) + bar_width / 2
            canvas.create_text(x, bottom + 9, text=f"{hour:02}", fill=c["muted"], font=("Segoe UI", 7))
        canvas.create_text(left, 7, text="WHEN LOOT IS CAPTURED · 7 DAYS", anchor="w", fill=c["secondary"], font=("Segoe UI Semibold", 8))
        canvas.create_text(right, 7, text="local hours", anchor="e", fill=c["muted"], font=("Segoe UI", 7))


class CommandCenter:
    """A native 3.0 page over the existing tracker and SQLite ledger."""

    def __init__(self, tracker, tabs):
        self.tracker = tracker
        self.app = tracker.app
        self.root = tracker.root
        c = self.app.colors
        self.last_refresh = 0.0
        self.last_overview = {}
        self._silver_cache = (None, None)
        self.status_until = 0.0
        self.closed = False
        from ui_scroll import notebook_page
        self.frame, page = notebook_page(tabs, "Command Center", c)
        # Home is inserted at index 0 by PlatformHome; put the command center
        # directly beside it when Tk allows moving the already-added tab.
        try:
            tabs.insert(1, self.frame)
        except tk.TclError:
            pass
        self._build(page)

    def _build(self, page):
        c = self.app.colors
        hero = tk.Frame(page, bg=c["panel"], highlightthickness=1, highlightbackground=c["line"])
        hero.pack(fill="x", pady=(0, 9))
        try:
            from game_overlay import accent_rail
            accent_rail(hero, 780)
        except Exception:
            pass
        head = tk.Frame(hero, bg=c["panel"], padx=13, pady=10)
        head.pack(fill="x")
        titles = tk.Frame(head, bg=c["panel"])
        titles.pack(side="left")
        tk.Label(titles, text="VISION 3.0 · COMMAND CENTER", bg=c["panel"], fg=c["bright"], font=("Segoe UI Semibold", 9)).pack(anchor="w")
        tk.Label(titles, text="Your recorded day, at a glance", bg=c["panel"], fg=c["text"], font=("Segoe UI Semibold", 19)).pack(anchor="w", pady=(2, 0))
        self.mode = tk.StringVar(value="LOCAL · READ-ONLY SUMMARY")
        tk.Label(head, textvariable=self.mode, bg=c["panel2"], fg=c["teal"], padx=9, pady=4, font=("Segoe UI Semibold", 8)).pack(side="right", padx=(8, 0))
        self.app.text_button(head, "CTRL+K PALETTE", self.open_palette).pack(side="right")
        self.app.text_button(head, "REFRESH", lambda: self.refresh(force=True)).pack(side="right", padx=(0, 6))

        cards = tk.Frame(page, bg=c["bg"])
        cards.pack(fill="x")
        self.kpis = {}
        self.details = {}
        labels = (("today", "TODAY"), ("week", "LAST 7 DAYS"), ("streak", "CURRENT STREAK"), ("best", "BEST DAY · 7D"))
        for index, (key, label) in enumerate(labels):
            cards.columnconfigure(index, weight=1, uniform="v3kpi")
            card = tk.Frame(cards, bg=c["panel"], padx=11, pady=10, highlightthickness=1, highlightbackground=c["line"])
            card.grid(row=0, column=index, sticky="nsew", padx=(0, 6))
            tk.Label(card, text=label, bg=c["panel"], fg=c["muted"], font=("Segoe UI Semibold", 8)).pack(anchor="w")
            number = self.kpis[key] = tk.StringVar(value="—")
            tk.Label(card, textvariable=number, bg=c["panel"], fg=c["teal"] if key == "today" else c["bright"], font=("Segoe UI Semibold", 19)).pack(anchor="w", pady=(4, 1))
            detail = self.details[key] = tk.StringVar(value="waiting for recorded history")
            tk.Label(card, textvariable=detail, bg=c["panel"], fg=c["secondary"], font=("Segoe UI", 8), wraplength=150, justify="left").pack(anchor="w")
        self.lifetime = tk.StringVar(value="Lifetime recorded units: waiting for history")
        tk.Label(page, textvariable=self.lifetime, bg=c["bg"], fg=c["muted"], font=("Segoe UI", 8), anchor="w").pack(fill="x", pady=(5, 0))

        trend_box = tk.Frame(page, bg=c["panel"], highlightthickness=1, highlightbackground=c["line"])
        trend_box.pack(fill="x", pady=(9, 0))
        trend_head = tk.Frame(trend_box, bg=c["panel"], padx=11, pady=7)
        trend_head.pack(fill="x")
        tk.Label(trend_head, text="TREND", bg=c["panel"], fg=c["text"], font=("Segoe UI Semibold", 12)).pack(side="left")
        self.trend_note = tk.StringVar(value="Accepted captured units only")
        tk.Label(trend_head, textvariable=self.trend_note, bg=c["panel"], fg=c["muted"], font=("Segoe UI", 8)).pack(side="right")
        self.trend = _TrendCanvas(trend_box, c)
        self.hourly = _HourCanvas(trend_box, c)

        goals = tk.Frame(page, bg=c["panel"], highlightthickness=1, highlightbackground=c["line"], padx=12, pady=10)
        goals.pack(fill="x", pady=(9, 0))
        goal_head = tk.Frame(goals, bg=c["panel"])
        goal_head.pack(fill="x")
        tk.Label(goal_head, text="GOALS & STREAK", bg=c["panel"], fg=c["text"], font=("Segoe UI Semibold", 12)).pack(side="left")
        self.goal_status = tk.StringVar(value="Goals are local preferences; missed drops never count.")
        tk.Label(goal_head, textvariable=self.goal_status, bg=c["panel"], fg=c["muted"], font=("Segoe UI", 8)).pack(side="right")
        fields = tk.Frame(goals, bg=c["panel"])
        fields.pack(fill="x", pady=(8, 4))
        prefs = getattr(self.tracker, "platform_preferences", {}) or {}
        daily = int(prefs.get("daily_goal", DAILY_DEFAULT) or DAILY_DEFAULT)
        weekly = int(prefs.get("weekly_goal", daily * 7) or daily * 7)
        silver = int(prefs.get("grind_silver_goal", 0) or 0)
        self.daily_goal = tk.StringVar(value=str(daily))
        self.weekly_goal = tk.StringVar(value=str(weekly))
        self.silver_goal = tk.StringVar(value=str(silver))
        for label, variable, width in (("Daily units", self.daily_goal, 9), ("Weekly units", self.weekly_goal, 10), ("Silver goal", self.silver_goal, 12)):
            field = tk.Frame(fields, bg=c["panel"])
            field.pack(side="left", padx=(0, 13))
            tk.Label(field, text=label, bg=c["panel"], fg=c["secondary"], font=("Segoe UI", 8)).pack(anchor="w")
            ttk.Entry(field, textvariable=variable, width=width, style="Vision.TEntry").pack(anchor="w", pady=(3, 0))
        self.app.action(fields, "SAVE GOALS", self.save_goals, primary=True).pack(side="left", padx=(2, 0), pady=(12, 0))
        self.daily_bar = ttk.Progressbar(goals, maximum=100, style="Vision.Horizontal.TProgressbar")
        self.daily_bar.pack(fill="x", pady=(5, 1))
        self.daily_text = tk.StringVar()
        tk.Label(goals, textvariable=self.daily_text, bg=c["panel"], fg=c["secondary"], font=("Segoe UI", 8)).pack(anchor="w")
        self.week_bar = ttk.Progressbar(goals, maximum=100, style="Vision.Horizontal.TProgressbar")
        self.week_bar.pack(fill="x", pady=(5, 1))
        self.week_text = tk.StringVar()
        tk.Label(goals, textvariable=self.week_text, bg=c["panel"], fg=c["secondary"], font=("Segoe UI", 8)).pack(anchor="w")
        self.silver_bar = ttk.Progressbar(goals, maximum=100, style="Vision.Horizontal.TProgressbar")
        self.silver_bar.pack(fill="x", pady=(5, 1))
        self.silver_text = tk.StringVar(value="Silver goal waiting for saved prices and recorded rows.")
        tk.Label(goals, textvariable=self.silver_text, bg=c["panel"], fg=c["secondary"], font=("Segoe UI", 8), justify="left", wraplength=730).pack(anchor="w")

        lower = tk.Frame(page, bg=c["bg"])
        lower.pack(fill="both", expand=True, pady=(9, 0))
        left = tk.Frame(lower, bg=c["panel"], highlightthickness=1, highlightbackground=c["line"])
        left.pack(side="left", fill="both", expand=True, padx=(0, 5))
        right = tk.Frame(lower, bg=c["panel"], highlightthickness=1, highlightbackground=c["line"])
        right.pack(side="right", fill="both", expand=True, padx=(5, 0))

        top_head = tk.Frame(left, bg=c["panel"], padx=10, pady=7)
        top_head.pack(fill="x")
        tk.Label(top_head, text="TOP ITEMS · 7 DAYS", bg=c["panel"], fg=c["text"], font=("Segoe UI Semibold", 11)).pack(side="left")
        self.app.text_button(top_head, "HISTORY", self.open_history).pack(side="right")
        self.items_tree = ttk.Treeview(left, columns=("item", "units", "events"), show="headings", style="Loot.Treeview", height=6)
        for name, label, width in (("item", "ITEM", 220), ("units", "UNITS", 75), ("events", "EVENTS", 65)):
            self.items_tree.heading(name, text=label)
            self.items_tree.column(name, width=width, minwidth=45, stretch=name == "item")
        self.items_tree.pack(fill="both", expand=True, padx=6, pady=(0, 6))
        self.items_tree.bind("<<TreeviewSelect>>", self._item_selected)
        self.items_tree.bind("<Double-1>", self._item_selected)
        self.items_empty = tk.StringVar(value="No accepted items in the last 7 days.")
        tk.Label(left, textvariable=self.items_empty, bg=c["panel"], fg=c["muted"], font=("Segoe UI", 8), padx=8, pady=4).pack(anchor="w")

        perf_head = tk.Frame(right, bg=c["panel"], padx=10, pady=7)
        perf_head.pack(fill="x")
        tk.Label(perf_head, text="READER HEALTH", bg=c["panel"], fg=c["text"], font=("Segoe UI Semibold", 11)).pack(side="left")
        self.app.text_button(perf_head, "RESET", self.reset_performance).pack(side="right")
        self.perf_state = tk.StringVar(value="Waiting for reader samples")
        self.perf_line = tk.StringVar(value="No reader measurements yet. Measurements come from the existing scan loop.")
        self.perf_reason = tk.StringVar(value="")
        tk.Label(right, textvariable=self.perf_state, bg=c["panel"], fg=c["teal"], font=("Segoe UI Semibold", 13), padx=8).pack(anchor="w", pady=(4, 0))
        tk.Label(right, textvariable=self.perf_line, bg=c["panel"], fg=c["secondary"], font=("Segoe UI", 8), padx=8, justify="left", wraplength=330).pack(anchor="w", pady=(2, 2))
        tk.Label(right, textvariable=self.perf_reason, bg=c["panel"], fg=c["warning"], font=("Segoe UI", 8), padx=8, justify="left", wraplength=330).pack(anchor="w")
        self.sessions_tree = ttk.Treeview(right, columns=("session", "time", "units"), show="headings", style="Loot.Treeview", height=5)
        for name, label, width in (("session", "RECENT SESSION", 180), ("time", "TIME", 75), ("units", "UNITS", 65)):
            self.sessions_tree.heading(name, text=label)
            self.sessions_tree.column(name, width=width, minwidth=45, stretch=name == "session")
        self.sessions_tree.pack(fill="both", expand=True, padx=6, pady=(6, 4))
        self.app.text_button(right, "OPEN SESSIONS", self.open_sessions).pack(anchor="e", padx=6, pady=(0, 6))

        actions = tk.Frame(page, bg=c["bg"])
        actions.pack(fill="x", pady=(9, 0))
        for label, action in (("OPEN GRIND", self.open_grind), ("SCAN TOOL + QUEST", self.scan_tools),
                              ("EXPORT WEEKLY RECAP", self.export_recap), ("COPY RECAP", self.copy_recap),
                              ("OPEN HISTORY", self.open_history), ("SETTINGS", self.app.open_settings)):
            self.app.text_button(actions, label, action).pack(side="left", padx=(0, 6))
        self.status = tk.StringVar(value="Local summary. No new OCR loop, no automated gameplay, no upload.")
        tk.Label(page, textvariable=self.status, bg=c["bg"], fg=c["muted"], font=("Segoe UI", 8), wraplength=780, justify="left").pack(anchor="w", pady=8)

    # -- refresh ------------------------------------------------------------
    def tick(self):
        try:
            if self.closed or not self.frame.winfo_exists():
                return
            if self.frame.winfo_ismapped():
                self.refresh()
        except tk.TclError:
            return
        except Exception as error:
            # The existing Insights loop must not be paused by a dashboard
            # display problem. Keep the page's own status local.
            self.status.set("Command Center refresh unavailable: " + str(error))

    def _say(self, message, hold=8.0):
        """Keep action feedback visible across the next few dashboard ticks."""
        self.status.set(message)
        self.status_until = time.monotonic() + hold

    def refresh(self, force=False):
        if self.closed or not self.frame.winfo_exists():
            return
        now = time.monotonic()
        if not force and now - self.last_refresh < 2.0:
            return
        self.last_refresh = now
        try:
            data = overview(self.tracker.ledger.db, 7)
        except Exception as error:
            self.status.set("Command Center analytics unavailable: " + str(error))
            return
        self.last_overview = data
        self.kpis["today"].set(compact_number(data.get("today_units")))
        self.kpis["week"].set(compact_number(data.get("week_units")))
        self.lifetime.set(f"Lifetime recorded units: {data.get('lifetime_units', 0):,}")
        try:
            craft = self.app.craft_state()
        except Exception:
            craft = None
        grinding = bool(getattr(getattr(self.tracker, 'insights', None), 'session', None) and self.tracker.insights.session.grinding)
        if grinding:
            self.mode.set("GRIND SESSION · LOCAL SUMMARY")
        elif craft is not None and getattr(craft, 'lite', False):
            self.mode.set("LITE USE · LOCAL SUMMARY")
        elif craft is not None and getattr(craft, 'detailed', False):
            self.mode.set("DETAILED CRAFT · LOCAL SUMMARY")
        else:
            self.mode.set("LOCAL · READ-ONLY SUMMARY")
        self.kpis["streak"].set(f"{data.get('current_streak', 0)}d")
        best = data.get("best_day")
        self.kpis["best"].set(compact_number(best.get("units")) if best else "—")
        self.details["today"].set(f"{data.get('active_days', 0)} active day(s) this week")
        delta = data.get("week_delta")
        self.details["week"].set(("vs previous week: " + _percent(delta)) if delta is not None else "no previous-week baseline")
        self.details["streak"].set(f"best streak: {data.get('best_streak', 0)} day(s)")
        self.details["best"].set(str(best.get("date")) if best else "no active day yet")
        self.trend_note.set(f"{data.get('week_units', 0):,} units this week · {data.get('active_days', 0)} active day(s)")
        self.trend.set_series(data.get("series") or [])
        self.hourly.set_values(data.get("hourly") or [0] * 24)
        self._refresh_goals(data)
        self._refresh_items(data.get("top_items") or [])
        self._refresh_performance()
        self._refresh_sessions()
        if time.monotonic() >= self.status_until:
            self.status.set("Local summary · accepted rows only · no new OCR loop · no automated gameplay · no upload.")

    def _refresh_goals(self, data):
        try:
            daily = max(1, int(str(self.daily_goal.get()).replace(",", "")))
        except ValueError:
            daily = DAILY_DEFAULT
        try:
            weekly = max(1, int(str(self.weekly_goal.get()).replace(",", "")))
        except ValueError:
            weekly = max(daily, WEEKLY_DEFAULT)
        today = int(data.get("today_units", 0) or 0)
        week = int(data.get("week_units", 0) or 0)
        self.daily_bar["value"] = min(100, today / daily * 100) if daily else 0
        self.week_bar["value"] = min(100, week / weekly * 100) if weekly else 0
        self.daily_text.set(f"Today {today:,} / {daily:,} units" + (" · GOAL COMPLETE" if today >= daily else f" · {max(0, daily - today):,} to go"))
        self.week_text.set(f"Week {week:,} / {weekly:,} units · {data.get('active_days', 0)} active day(s)" + (" · COMPLETE" if week >= weekly else ""))
        try:
            silver = max(0, int(str(self.silver_goal.get()).replace(",", "")))
        except ValueError:
            silver = 0
        # With no silver goal, do not load the price book or scan the week. That
        # work was measured at about 31 ms on the Tk thread every refresh.
        value, unpriced = self._week_silver() if silver else (None, 0)
        if silver and value is not None:
            self.silver_bar["value"] = min(100, value / silver * 100)
            self.silver_text.set(f"Silver {value:,} / {silver:,} priced this week" + (" · GOAL COMPLETE" if value >= silver else f" · {silver - value:,} to go") + (f" · {unpriced} unpriced item type(s) excluded" if unpriced else ""))
        elif silver:
            self.silver_bar["value"] = 0
            self.silver_text.set(f"Silver goal {silver:,} · no saved prices for this week's items yet")
        else:
            self.silver_bar["value"] = 0
            self.silver_text.set("Silver goal off · item goals remain local and optional.")

    def _week_silver(self):
        """Value the last seven days from the existing price book, without OCR."""
        try:
            from item_names import canonical_item
            from datetime import date, timedelta
            end = date.today()
            start = end - timedelta(days=6)
            price_book = self.tracker.insights.prices
            key = (self.tracker.ledger.revision, getattr(price_book, 'revision', 0), end.isoformat())
            if self._silver_cache[0] == key:
                return self._silver_cache[1]
            prices = price_book.all()
            lookup = dict(prices)
            for quote in prices.values():
                if quote.get('market_name'):
                    lookup.setdefault(quote['market_name'], quote)
            rows = self.tracker.ledger.db.execute(
                "SELECT item, SUM(quantity) FROM loot WHERE recorded_at >= ? AND recorded_at < ? GROUP BY item",
                (start.isoformat(), (end + timedelta(days=1)).isoformat()),
            )
            value = 0
            unpriced = 0
            for item, quantity in rows:
                quote = lookup.get(canonical_item(item))
                if quote and quote.get('unit_price') is not None:
                    value += int(quantity or 0) * int(quote['unit_price'])
                else:
                    unpriced += 1
            result = (value, unpriced)
            self._silver_cache = (key, result)
            return result
        except Exception:
            return (None, 0)

    def _item_selected(self, _event=None):
        selection = self.items_tree.selection()
        if not selection:
            return
        values = self.items_tree.item(selection[0], "values")
        if values and values[0]:
            self._say(f"Opening {values[0]} in recorded history.")
            self.show_history_item(values[0])

    def _refresh_items(self, items):
        tree = self.items_tree
        tree.delete(*tree.get_children())
        for index, item in enumerate(items):
            tree.insert("", "end", iid=str(index), values=(item.get("item", ""), f"{int(item.get('quantity', 0)):,}", f"{int(item.get('events', 0)):,}"))
        self.items_empty.set("No accepted items in the last 7 days." if not items else "Select an item to reveal it in History below.")

    def _refresh_performance(self):
        monitor = getattr(self.app, "performance", None)
        if not isinstance(monitor, PerformanceMonitor):
            self.perf_state.set("Reader monitor unavailable")
            return
        snapshot = monitor.snapshot()
        health = monitor.health()
        reader = snapshot["reader"]
        gap = snapshot["capture_gap"]
        reader_p95 = "—" if reader["p95"] is None else f"{reader['p95']:.2f}s"
        gap_p95 = "—" if gap["p95"] is None else f"{gap['p95']:.2f}s"
        self.perf_state.set("OK · measured samples" if health["status"] == "ok" else health["status"].upper())
        self.perf_line.set(
            f"reader p95 {reader_p95} · gap p95 {gap_p95} · "
            f"{snapshot['samples']} sample(s) · saved {snapshot['saved']:,} / recognized {snapshot['recognized']:,}"
        )
        self.perf_reason.set(" · ".join(health.get("reasons") or []) or "Measurements are local timing guards, not an OCR accuracy claim.")

    def _refresh_sessions(self):
        tree = self.sessions_tree
        tree.delete(*tree.get_children())
        session = getattr(getattr(self.tracker, "insights", None), "session", None)
        live_id = getattr(session, "id", None) if session is not None and not getattr(session, "ended", False) else None
        live_seconds = None
        if live_id is not None and getattr(session, "activity", "") in ("Grinding", "Treasure hunt"):
            live_seconds = getattr(getattr(session, "clock", None), "seconds", None)
        try:
            # This is deliberately the lean three-column query. Loading full
            # session rows and valuing every item here cost 2.3 s for a 100k-row
            # active session in the local benchmark, while the dashboard shows
            # only these values. The Grind page keeps its full summaries.
            rows = recent_sessions(
                self.tracker.ledger.db,
                5,
                live_id=live_id,
                live_seconds=live_seconds,
            )
        except Exception:
            rows = []
        for row in rows:
            tree.insert("", "end", values=(row.get("spot") or "Untitled", duration_text(row.get("observed_seconds")), f"{int(row.get('units', 0)):,}"))

    # -- actions ------------------------------------------------------------
    def save_goals(self):
        try:
            daily = int(str(self.daily_goal.get()).replace(",", ""))
            weekly = int(str(self.weekly_goal.get()).replace(",", ""))
            silver = int(str(self.silver_goal.get()).replace(",", ""))
            assert 1 <= daily <= 100_000_000
            assert 1 <= weekly <= 1_000_000_000
            assert 0 <= silver <= 1_000_000_000_000_000
        except (ValueError, AssertionError):
            self.goal_status.set("Enter daily/weekly units from 1 to the limit, and a nonnegative silver goal.")
            return
        try:
            self.tracker.save_goal_preferences(daily=daily, weekly=weekly, silver=silver)
        except ValueError as error:
            self.goal_status.set(str(error))
            return
        self.goal_status.set("Goals saved locally. History is unchanged.")
        self._say("Goals saved locally. History is unchanged.")
        self.refresh(force=True)

    def reset_performance(self):
        monitor = getattr(self.app, "performance", None)
        if isinstance(monitor, PerformanceMonitor):
            monitor.reset()
            self._say("Reader samples cleared; future scans will build a fresh measurement window.")
            self._refresh_performance()

    def open_palette(self):
        palette = getattr(self.app, "palette", None)
        if palette is not None:
            palette.open()
        else:
            self._say("Command palette is unavailable in this build.")

    def open_grind(self):
        self.app.open_activity("grind")

    def open_sessions(self):
        self.app.open_activity("sessions")

    def open_history(self):
        if not self.tracker.window:
            self.tracker.open()
        self.tracker.tabs.select(self.tracker.tree.master)

    def scan_tools(self):
        self.app.rescan_tools()

    def _report(self):
        return build_report(
            self.tracker.ledger.db,
            days=7,
            preferences={"platform_preferences": getattr(self.tracker, "platform_preferences", {})},
        )

    def export_recap(self):
        path = filedialog.asksaveasfilename(
            parent=self.tracker.window or self.root,
            defaultextension=".md",
            initialfile="BDO-Vision-weekly-recap.md",
            filetypes=[("Markdown", "*.md"), ("JSON", "*.json")],
        )
        if not path:
            return
        try:
            format = "json" if str(path).casefold().endswith(".json") else "md"
            write_report(self._report(), path, format)
            self._say(f"Private weekly recap saved as {Path(path).name}.")
        except Exception as error:
            messagebox.showerror("Weekly recap", str(error), parent=self.tracker.window or self.root)

    def copy_recap(self):
        try:
            text = render_markdown(self._report())
            self.root.clipboard_clear()
            self.root.clipboard_append(text)
            self._say("Weekly recap copied to the clipboard. Nothing was uploaded.")
        except Exception as error:
            self._say("Could not copy recap: " + str(error))

    def show_history_item(self, item):
        self.open_history()
        tree = self.tracker.tree
        if not tree or not tree.winfo_exists():
            return
        wanted = str(item).casefold()
        for iid in tree.get_children():
            values = tree.item(iid, "values")
            if len(values) > 1 and wanted in str(values[1]).casefold():
                tree.selection_set(iid)
                tree.see(iid)
                break

    def close(self):
        self.closed = True

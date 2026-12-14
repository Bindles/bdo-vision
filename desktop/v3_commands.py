"""Fresh palette commands for the 3.0 application wiring.

This module only builds command metadata; it never invokes an action until the
palette user selects one. Item commands come from the complete accepted ledger,
not just the visible top-items table, so older recorded items stay searchable.
"""


def palette_commands(tracker):
    app = tracker.app
    center = getattr(tracker, "command_center", None)
    commands = []

    def add(identifier, title, action, section, subtitle="", keywords=""):
        commands.append({
            "id": identifier,
            "title": title,
            "subtitle": subtitle,
            "section": section,
            "keywords": keywords,
            "action": action,
        })

    for label, section in (
        ("Home", "home"), ("Craft", "craft"), ("Grind", "grind"),
        ("Quests", "quests"), ("Sessions", "sessions"), ("Silver", "silver"),
        ("CP Info", "cp"), ("Imperial", "imperial"), ("OCR reader", "reader"),
        ("Command Center", "command"),
    ):
        add("go:" + section, "Open " + label,
            lambda target=section: app.open_activity(target), "Navigate", "Workspace page")

    for identifier, title, action, section in (
        ("action:scan", "Scan tool + quest", app.rescan_tools, "Reader"),
        ("action:dock", "Open Vision dock", app.open_dock, "Window"),
        ("action:settings", "Open settings", app.open_settings, "Window"),
        ("action:craft-pause", "Pause / resume craft", app.toggle_craft_pause, "Craft"),
        ("action:grind", "Open grind sessions", lambda: app.open_activity("grind"), "Grind"),
        ("action:history", "Open recorded loot", lambda: app.open_activity("sessions"), "History"),
        ("action:export", "Export recorded loot CSV", lambda: tracker.export(), "History"),
    ):
        add(identifier, title, action, section)

    if center is not None:
        add("action:recap", "Export weekly recap", center.export_recap, "Command Center", "Private Markdown or JSON")
        add("action:recap-copy", "Copy weekly recap", center.copy_recap, "Command Center", "Clipboard only")
        add("action:command-refresh", "Refresh Command Center",
            lambda: center.refresh(force=True), "Command Center")
        try:
            revision = getattr(tracker.ledger, "revision", None)
            try:
                data_version = tracker.ledger.db.execute("PRAGMA data_version").fetchone()[0]
            except Exception:
                data_version = None
            cache = getattr(tracker, "_palette_items", None)
            if cache and cache[0] == (revision, data_version):
                rows = cache[1]
            else:
                rows = list(tracker.ledger.db.execute(
                    "SELECT item,SUM(quantity) FROM loot GROUP BY item "
                    "ORDER BY SUM(quantity) DESC,item COLLATE NOCASE"
                ))
                tracker._palette_items = ((revision, data_version), rows)
            for name, quantity in rows:
                if not name:
                    continue
                add("item:" + str(name).casefold(), "Find " + str(name),
                    lambda value=name: center.show_history_item(value),
                    "Recorded item", "All accepted history", f"{int(quantity or 0):,} units")
        except Exception:
            pass

    try:
        for meta in tracker.insights.session.history()[:6]:
            label = meta.get("label") or "Session"
            add("session:" + str(meta.get("id")), "Open session: " + label,
                lambda value=meta.get("id"): _open_session(app, tracker, value), "Session",
                f"{meta.get('activity') or 'Other'} · {meta.get('id')}")
    except Exception:
        pass
    return commands


def _open_session(app, tracker, session_id):
    app.open_activity("sessions")
    tree = tracker.insights.sessions_tree
    if tree and tree.winfo_exists() and session_id and tree.exists(session_id):
        tree.selection_set(session_id)
        tree.see(session_id)

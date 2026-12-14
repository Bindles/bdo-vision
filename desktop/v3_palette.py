"""Keyboard-first command palette for BDO Vision 3.0.

The palette is deliberately only a navigator: it never captures the screen, runs
OCR, opens a market request or starts a session. The application supplies fresh
commands (and their actions) through ``provider``; this module ranks them and
runs the selected action on the Tk main thread.
"""

from __future__ import annotations

import tkinter as tk
from collections.abc import Iterable, Mapping
from dataclasses import dataclass
from typing import Any, Callable

FALLBACK_COLORS = {
    "bg": "#0c0e16",
    "panel": "#151924",
    "panel2": "#202537",
    "line": "#39394f",
    "muted": "#abb3ca",
    "secondary": "#d0d4e4",
    "text": "#f0effa",
    "violet": "#6943ba",
    "violet2": "#54358f",
    "bright": "#cfbeff",
    "warning": "#f6cd8e",
}


def _text(value: Any) -> str:
    return " ".join(str(value or "").casefold().split())


def _single_score(query: str, text: str) -> int | None:
    """Score one normalized phrase against one normalized field."""
    if not query:
        return 0
    if not text:
        return None
    if query == text:
        return 10_000
    length_penalty = min(900, max(0, len(text) - len(query)))
    if text.startswith(query):
        return 9_000 - length_penalty
    words = text.split()
    for word in words:
        if word.startswith(query):
            return 8_000 - min(800, len(text) - len(query))
    position = text.find(query)
    if position >= 0:
        return 7_000 - min(900, position * 10 + len(text) - len(query))
    # A tokenized query can match words in any order (for example
    # "grind start" -> "Start grind"). Keep it below a contiguous match.
    tokens = query.split()
    if len(tokens) > 1:
        token_scores = [_single_score(token, text) for token in tokens]
        if all(score is not None for score in token_scores):
            return sum(score for score in token_scores if score is not None) // len(tokens) - 500
        return None
    # Ordered subsequence, with small bonuses for adjacent and word-start hits.
    index = 0
    bonus = 0
    previous = -2
    for position, character in enumerate(text):
        if index < len(query) and character == query[index]:
            if position == previous + 1:
                bonus += 20
            if position == 0 or text[position - 1] == " ":
                bonus += 35
            previous = position
            index += 1
            if index == len(query):
                return 1_000 + len(query) * 10 + bonus - min(500, len(text) // 4)
    return None


def fuzzy_score(query: Any, text: Any) -> int | None:
    """Return a deterministic integer score, or ``None`` when there is no match.

    Exact, prefix and word-boundary matches intentionally outrank a contiguous
    substring, which in turn outranks an ordered subsequence. An empty query is
    a neutral match with score 0.
    """
    normalized_query = _text(query)
    normalized_text = _text(text)
    return _single_score(normalized_query, normalized_text)


def _keywords(value: Any) -> list[str]:
    if value is None:
        return []
    if isinstance(value, str):
        return [part.strip() for part in value.replace(";", ",").split(",") if part.strip()]
    if isinstance(value, Iterable):
        return [str(part).strip() for part in value if str(part).strip()]
    return [str(value).strip()]


def _char_mask(text: str) -> int:
    """A 64-bit character bloom filter for a cheap fuzzy-match rejection.

    Whitespace is excluded because the tokenized matcher can match "x y"
    against "yx". The mask must not require a separator that the scorer ignores.
    """
    mask = 0
    for character in text:
        if character.isspace():
            continue
        mask |= 1 << (ord(character) & 63)
    return mask


def _field_score(query: str, query_mask: int, text: str, text_mask: int) -> int | None:
    # A fuzzy match needs every query character somewhere in the text. This
    # rejects most non-matches before the character-by-character subsequence
    # walk; a false positive only costs the normal score.
    if query and query_mask & ~text_mask:
        return None
    return _single_score(query, text)


@dataclass(frozen=True, slots=True)
class _PreparedCommand:
    command: dict[str, Any]
    title: str
    title_mask: int
    subtitle: str
    subtitle_mask: int
    section: str
    section_mask: int
    keywords: tuple[tuple[str, int], ...]
    title_sort: str
    order: int


def _prepared_score(query: str, query_mask: int, entry: _PreparedCommand) -> int | None:
    """Score normalized fields. The palette builds them once, not per keypress."""
    title_score = _field_score(query, query_mask, entry.title, entry.title_mask)
    subtitle_score = _field_score(query, query_mask, entry.subtitle, entry.subtitle_mask)
    section_score = _field_score(query, query_mask, entry.section, entry.section_mask)
    keyword_score = max(
        (
            score
            for score in (
                _field_score(query, query_mask, keyword, keyword_mask)
                for keyword, keyword_mask in entry.keywords
            )
            if score is not None
        ),
        default=None,
    )
    # Title evidence dominates; the other fields can still find a command when
    # its title does not contain the user's words.
    weighted = (
        (title_score, 3),
        (keyword_score, 2),
        (subtitle_score, 2),
        (section_score, 1),
    )
    matches = [score * weight for score, weight in weighted if score is not None]
    return max(matches) if matches else None


class PreparedSearch:
    """A reusable command index for interactive filtering.

    Normalization and duplicate removal happen once. Each keystroke then scores
    the prepared text and copies only the commands that are returned. The
    public :func:`search` helper uses the same path for one-off callers.
    """

    def __init__(self, commands: Iterable[Mapping[str, Any]]):
        self.entries: list[_PreparedCommand] = []
        seen: set[Any] = set()
        for order, command in enumerate(commands):
            if not isinstance(command, Mapping):
                continue
            identifier = command.get("id")
            if identifier is not None:
                if identifier in seen:
                    continue
                seen.add(identifier)
            copied = dict(command)
            title = _text(copied.get("title", ""))
            subtitle = _text(copied.get("subtitle", ""))
            section = _text(copied.get("section", ""))
            keywords = tuple(
                (keyword, _char_mask(keyword))
                for keyword in (_text(part) for part in _keywords(copied.get("keywords")))
            )
            self.entries.append(
                _PreparedCommand(
                    command=copied,
                    title=title,
                    title_mask=_char_mask(title),
                    subtitle=subtitle,
                    subtitle_mask=_char_mask(subtitle),
                    section=section,
                    section_mask=_char_mask(section),
                    keywords=keywords,
                    title_sort=str(copied.get("title", "")).casefold(),
                    order=order,
                )
            )

    def search(self, query: Any, limit: int = 8) -> list[dict[str, Any]]:
        """Rank prepared commands, returning copies with an integer ``_score``."""
        if limit <= 0:
            return []
        normalized = _text(query)
        query_mask = _char_mask(normalized)
        ranked: list[tuple[int, str, int, dict[str, Any]]] = []
        for entry in self.entries:
            score = _prepared_score(normalized, query_mask, entry)
            if score is None:
                continue
            command = dict(entry.command)
            command["_score"] = score
            ranked.append((score, entry.title_sort, entry.order, command))
        ranked.sort(key=lambda row: (-row[0], row[1], row[2]))
        return [item[3] for item in ranked[: int(limit)]]


def search(commands: Iterable[Mapping[str, Any]], query: Any, limit: int = 8) -> list[dict[str, Any]]:
    """Filter and rank commands, returning copies with an integer ``_score``.

    Duplicate ``id`` values keep the first occurrence. The result is stable:
    score descending, then title casefold, then the original order.
    """
    return PreparedSearch(commands).search(query, limit)


class CommandPalette:
    """A small Toplevel overlay; the application supplies the command list."""

    WIDTH = 640
    HEIGHT = 440

    def __init__(self, app: Any, provider: Callable[[], Iterable[Mapping[str, Any]]]):
        self.app = app
        self.provider = provider
        self.root = getattr(app, "root", None)
        self.colors = dict(FALLBACK_COLORS)
        self.colors.update(getattr(app, "colors", {}) or {})
        self.window: tk.Toplevel | None = None
        self.entry: tk.Entry | None = None
        self.listbox: tk.Listbox | None = None
        self.error = tk.StringVar(value="")
        self.query = tk.StringVar(value="")
        self.commands: list[Mapping[str, Any]] = []
        self._search_index: PreparedSearch | None = None
        self.results: list[dict[str, Any]] = []
        self._bound_root: Any = None
        self._trace: str | None = None

    # -- shortcut ownership -------------------------------------------------
    def bind(self, root: Any = None) -> None:
        """Install one application-wide Ctrl+K binding.

        ``bind_all`` is deliberate: the workspace, dock and palette-adjacent
        child widgets each have their own bind tag chain, so binding only the
        root would work on the main window and fail when an Entry or Button in
        the workspace has focus.
        """
        widget = root or self.root
        if widget is None or widget is self._bound_root:
            return
        try:
            widget.bind_all("<Control-k>", self._shortcut, add="+")
            widget.bind_all("<Control-K>", self._shortcut, add="+")
        except tk.TclError:
            return
        self._bound_root = widget

    def _shortcut(self, _event: Any = None) -> str:
        self.toggle()
        return "break"

    def toggle(self) -> None:
        if self.window is not None and self.window.winfo_exists():
            self.close()
        else:
            self.open()

    # -- lifecycle ----------------------------------------------------------
    def open(self) -> None:
        self.bind(self.root)
        if self.window is not None and self.window.winfo_exists():
            self._reload()
            try:
                self.window.deiconify()
                self.window.lift()
                self.window.focus_force()
                if self.entry is not None:
                    self.entry.focus_set()
            except tk.TclError:
                pass
            return
        c = self.colors
        window = tk.Toplevel(self.root) if self.root is not None else tk.Tk()
        self.window = window
        window.title("BDO Vision · Command Center")
        window.configure(bg=c["bg"])
        window.minsize(460, 300)
        window.geometry(self._geometry())
        window.protocol("WM_DELETE_WINDOW", self.close)
        frame = tk.Frame(window, bg=c["bg"], padx=14, pady=12)
        frame.pack(fill="both", expand=True)
        header = tk.Frame(frame, bg=c["bg"])
        header.pack(fill="x")
        tk.Label(
            header,
            text="COMMAND CENTER",
            bg=c["bg"],
            fg=c["bright"],
            font=("Segoe UI Semibold", 10),
        ).pack(side="left")
        tk.Label(
            header,
            text="Navigate without leaving the keyboard",
            bg=c["bg"],
            fg=c["muted"],
            font=("Segoe UI", 8),
        ).pack(side="right")
        tk.Label(
            frame,
            text="Type a command, page, item or action",
            bg=c["bg"],
            fg=c["muted"],
            font=("Segoe UI", 9),
        ).pack(anchor="w", pady=(10, 3))
        entry = tk.Entry(
            frame,
            textvariable=self.query,
            bg=c["panel2"],
            fg=c["text"],
            insertbackground=c["text"],
            relief="flat",
            highlightthickness=1,
            highlightbackground=c["line"],
            highlightcolor=c["violet"],
            font=("Segoe UI", 12),
        )
        self.entry = entry
        entry.pack(fill="x", ipady=7)
        body = tk.Frame(frame, bg=c["panel"], highlightthickness=1, highlightbackground=c["line"])
        body.pack(fill="both", expand=True, pady=(8, 0))
        listbox = tk.Listbox(
            body,
            bg=c["panel"],
            fg=c["text"],
            selectbackground=c["violet"],
            selectforeground=c["text"],
            activestyle="none",
            highlightthickness=0,
            relief="flat",
            font=("Segoe UI", 10),
            exportselection=False,
        )
        self.listbox = listbox
        listbox.pack(side="left", fill="both", expand=True, padx=(4, 0), pady=4)
        scroll = tk.Scrollbar(body, orient="vertical", command=listbox.yview)
        scroll.pack(side="right", fill="y")
        listbox.configure(yscrollcommand=scroll.set)
        self.error_label = tk.Label(
            frame,
            textvariable=self.error,
            bg=c["bg"],
            fg=c.get("warning", "#f6cd8e"),
            anchor="w",
            justify="left",
            font=("Segoe UI", 9),
            wraplength=self.WIDTH - 40,
        )
        self.error_label.pack(fill="x", pady=(7, 0))
        footer = tk.Frame(frame, bg=c["bg"])
        footer.pack(fill="x", pady=(5, 0))
        tk.Label(
            footer,
            text="Enter to run · Esc to close",
            bg=c["bg"],
            fg=c["muted"],
            font=("Segoe UI", 8),
        ).pack(side="left")
        tk.Label(
            footer,
            text="Ctrl+K",
            bg=c["panel2"],
            fg=c["bright"],
            padx=5,
            font=("Segoe UI Semibold", 8),
        ).pack(side="right")
        self._trace = self.query.trace_add("write", lambda *_args: self._filter())
        entry.bind("<Return>", lambda _event: self._invoke_selected() or "break")
        entry.bind("<KP_Enter>", lambda _event: self._invoke_selected() or "break")
        entry.bind("<Escape>", lambda _event: self._escape())
        window.bind("<Escape>", lambda _event: self._escape())
        entry.bind("<Up>", lambda _event: self._move(-1))
        entry.bind("<Down>", lambda _event: self._move(1))
        entry.bind("<Prior>", lambda _event: self._move(-6))
        entry.bind("<Next>", lambda _event: self._move(6))
        listbox.bind("<ButtonRelease-1>", self._click)
        listbox.bind("<Double-Button-1>", self._click)
        try:
            entry.focus_set()
        except tk.TclError:
            pass
        self._reload()
        try:
            window.deiconify()
            window.lift()
            entry.focus_force()
            window.update_idletasks()
        except tk.TclError:
            pass

    def _geometry(self) -> str:
        width, height = self.WIDTH, self.HEIGHT
        try:
            x = self.root.winfo_rootx() if self.root is not None else 0
            y = self.root.winfo_rooty() if self.root is not None else 0
            root_width = self.root.winfo_width() if self.root is not None else 0
            root_height = self.root.winfo_height() if self.root is not None else 0
            screen_width = self.root.winfo_screenwidth() if self.root is not None else width
            screen_height = self.root.winfo_screenheight() if self.root is not None else height
        except tk.TclError:
            x = y = root_width = root_height = 0
            screen_width, screen_height = width, height
        left = x + max(0, (root_width - width) // 2) if root_width > 0 else (screen_width - width) // 2
        top = y + max(24, root_height // 5) if root_height > 0 else (screen_height - height) // 3
        left = max(0, min(max(0, screen_width - width), left))
        top = max(0, min(max(0, screen_height - height), top))
        return f"{width}x{height}+{left}+{top}"

    def close(self) -> None:
        window, self.window = self.window, None
        if self._trace is not None:
            try:
                self.query.trace_remove("write", self._trace)
            except tk.TclError:
                pass
            self._trace = None
        if window is not None:
            try:
                window.destroy()
            except tk.TclError:
                pass
        self.results = []
        self._search_index = None
        self.commands.clear()
        self.listbox = None
        self.entry = None
        self.error.set("")
        self.query.set("")

    # -- filtering and invocation ------------------------------------------
    def _reload(self) -> None:
        self.error.set("")
        try:
            commands = list(self.provider() or [])
        except Exception as error:  # one bad provider must not kill the palette
            commands = []
            self._show_error(error)
        # PreparedSearch makes the one owned copy. Keeping the provider's
        # mappings here avoids a second full copy of a large item catalog.
        self.commands = [command for command in commands if isinstance(command, Mapping)]
        self._search_index = PreparedSearch(self.commands)
        self._filter()

    def _filter(self) -> None:
        if self.listbox is None:
            return
        selected = self._selected_index()
        if self._search_index is None:
            self._search_index = PreparedSearch(self.commands)
        self.results = self._search_index.search(self.query.get())
        self.listbox.delete(0, "end")
        if not self.results:
            self.listbox.insert("end", "No matching commands")
            self.listbox.selection_clear(0, "end")
            return
        for command in self.results:
            title = str(command.get("title", "Untitled"))
            subtitle = str(command.get("subtitle", "") or "")
            section = str(command.get("section", "") or "")
            suffix = " · ".join(part for part in (subtitle, section) if part)
            self.listbox.insert("end", f"{title}    {suffix}".rstrip())
        index = min(max(0, selected if selected is not None else 0), len(self.results) - 1)
        self.listbox.selection_set(index)
        self.listbox.activate(index)
        self.listbox.see(index)

    def _selected_index(self) -> int | None:
        if self.listbox is None:
            return None
        selection = self.listbox.curselection()
        return int(selection[0]) if selection else None

    def _move(self, delta: int) -> str:
        if self.listbox is None or not self.results:
            return "break"
        current = self._selected_index() or 0
        index = (current + delta) % len(self.results)
        self.listbox.selection_clear(0, "end")
        self.listbox.selection_set(index)
        self.listbox.activate(index)
        self.listbox.see(index)
        return "break"

    def _click(self, event: Any) -> str:
        if self.listbox is None:
            return "break"
        try:
            index = int(self.listbox.nearest(event.y))
        except (TypeError, tk.TclError):
            return "break"
        if 0 <= index < len(self.results):
            self.listbox.selection_clear(0, "end")
            self.listbox.selection_set(index)
            self._invoke(index)
        return "break"

    def _invoke_selected(self) -> str:
        index = self._selected_index()
        if index is not None:
            self._invoke(index)
        return "break"

    def _invoke(self, index: int) -> None:
        if not 0 <= index < len(self.results):
            return
        command = self.results[index]
        action = command.get("action")
        if not callable(action):
            self._show_error(RuntimeError("This command has no action."))
            return
        try:
            action()
        except Exception as error:  # keep the palette open so the user can retry
            self._show_error(error)
            return
        self.close()

    def _escape(self) -> str:
        self.close()
        return "break"

    def _show_error(self, error: BaseException) -> None:
        message = f"Could not run: {type(error).__name__}: {error}"
        self.error.set(message[:240])
        if self.error_label is not None and self.error_label.winfo_exists():
            self.error_label.configure(fg=self.colors.get("warning", "#f6cd8e"))

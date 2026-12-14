"""Compact live dashboard, with settings reachable even when click-through is on."""
import tkinter as tk
from tkinter import ttk
from game_overlay import (OverlaySurface, accent_rail, label, button, INK, PANEL,
                          LINE, TEXT, MUTED, VIOLET, TEAL, GOLD, geometry, work_area)
from overlay_layout import preferences, compact_silver, clear_position
from live_dock import reader_areas
from tracking_core import CraftPhase


DOCK_ACTION = '#211934'
LIVE_WASH = '#132a2c'
IDLE_WASH = '#211b30'
CAUTION_WASH = '#30251f'


def hud_text(parent, text, size, color=TEXT, *, strong=False, numeric=False):
    family = 'Cascadia Mono' if numeric else 'Segoe UI Semibold' if strong else 'Segoe UI'
    return tk.Label(parent, text=text, fg=color, bg=parent.cget('bg'),
                    font=(family, -size), anchor='w', padx=0, pady=0, bd=0, highlightthickness=0)


def hud_button(parent, text, command, *, primary=False, padding=8):
    return tk.Button(parent, text=text, command=command,
                     bg=DOCK_ACTION if primary else parent.cget('bg'),
                     fg=VIOLET if primary else TEXT,
                     activebackground='#3d2d59', activeforeground=TEXT,
                     relief='flat', bd=0, highlightthickness=0,
                     font=('Segoe UI Semibold', -11), padx=padding, pady=4,
                     takefocus=False, cursor='hand2')


class LiveHUD:
    def __init__(self, live):
        self.live = live;self.tracker = live.grind.tracker;self.app = self.tracker.app
        self.options = preferences(self.tracker.platform_preferences.get('overlay'))
        wide = self.options['density'] == 'Comfortable';self.width = 380 if wide else 320
        self.surface = OverlaySurface(self.app.root, 'Vision · Grind overlay', (self.width, 284 if wide else 268), self.options, self.save_position)
        self.surface.protected = lambda: reader_areas(self.tracker)
        self.last_protected = None
        body = self.surface.body
        accent_rail(body, self.width - 2)
        head = tk.Frame(body, bg=INK)
        head.pack(fill='x', padx=10, pady=(7, 5))
        mark = hud_text(head, '◆', 13, VIOLET)
        mark.pack(side='left', padx=(0, 6))
        self.brand = hud_text(head, 'Vision', 14, strong=True)
        self.brand.pack(side='left')
        self.mode = hud_text(head, 'GRIND', 9, MUTED, strong=True)
        self.mode.pack(side='left', padx=(6, 0))
        hud_button(head, '×', self.dismiss, padding=5).pack(side='right')
        self.craft_button = hud_button(head, 'Craft', self.app.show_dock_craft, primary=True)
        self.craft_button.pack(side='right', padx=(2, 3))
        self.setup_button = hud_button(head, 'Setup', self.live.settings)
        self.setup_button.pack(side='right')
        self.apps_button = hud_button(head, 'Apps', self.open_apps)
        self.apps_button.pack(side='right')
        self.surface.draggable(head, mark, self.brand, self.mode)
        self.surface.follow=self.follow_panels
        self.surface.feedback = self.drag_feedback

        state = tk.Frame(body, bg=IDLE_WASH, padx=8, pady=4)
        state.pack(fill='x', padx=10)
        self.state = state
        self.dot = hud_text(state, '●', 9, VIOLET)
        self.dot.pack(side='left', padx=(0, 6))
        self.status = hud_text(state, 'READY · Start a grind run', 11, VIOLET, strong=True)
        self.status.pack(side='left', fill='x', expand=True)

        metrics = tk.Frame(body, bg=INK)
        metrics.pack(fill='x', padx=10, pady=7)
        metrics.columnconfigure((0, 1), weight=1, uniform='metrics')
        self.value_label, self.value = self.metric(metrics, 0, 'RECORDED VALUE', TEXT, wide)
        self.rate_label, self.rate = self.metric(metrics, 1, 'SILVER / OBSERVED H', TEAL, wide)

        progress = tk.Frame(body, bg=INK)
        progress.pack(fill='x', padx=11, pady=(0, 7))
        self.goal = hud_text(progress, 'Set a silver goal in Grind', 11, MUTED)
        self.goal.pack(fill='x')
        self.bar = tk.Canvas(progress, height=4, bg=LINE, bd=0, highlightthickness=0)
        self.bar.pack(fill='x', pady=(4, 0))
        self.fill = self.bar.create_rectangle(0, 0, 0, 4, fill=VIOLET, outline='')

        signals = tk.Frame(body, bg=PANEL, padx=8, pady=5)
        signals.pack(fill='x', padx=10)
        self.latest_caption, self.latest = self.detail(signals, 0, 'LOOT', 'Waiting for accepted loot', TEXT)
        _, self.guild = self.detail(signals, 1, 'QUEST', 'No verified snapshot', GOLD)
        _, self.time = self.detail(signals, 2, 'TIME', 'Observed —  /  excluded —', MUTED)
        footer = tk.Frame(body, bg=INK)
        footer.pack(fill='x', side='bottom', padx=10, pady=(2, 5))
        self.pause = hud_button(footer, 'PAUSE / RESUME', self.live.grind.pause, primary=True)
        self.pause.pack(side='left')
        self.overview_button = hud_button(footer, 'Live', lambda:self.app.open_activity('home',toggle=True))
        self.overview_button.pack(side='left', padx=(3, 0))
        self.tracking_button = hud_button(footer, 'Tracking', lambda:self.app.show_timer(toggle=True))
        self.tracking_button.pack(side='right')
        self.grind_button = hud_button(footer, 'Grind', lambda:self.app.open_activity('grind',toggle=True))
        self.grind_button.pack(side='right')
        self.key = None;self.surface.place();self.shown = self.surface.show()

    @staticmethod
    def metric(parent, column, title, color, wide):
        card = tk.Frame(parent, bg=PANEL, highlightbackground=LINE, highlightthickness=1, padx=9, pady=6)
        card.grid(row=0, column=column, sticky='nsew', padx=(0, 3) if column == 0 else (3, 0))
        caption = hud_text(card, title, 10, MUTED, strong=True)
        caption.pack(fill='x')
        value = hud_text(card, '—', 25 if wide else 23, color, numeric=True)
        value.pack(pady=(3, 0), fill='x')
        return caption, value

    @staticmethod
    def detail(parent, row, title, value, color):
        caption = hud_text(parent, title, 9, MUTED, strong=True)
        caption.grid(row=row, column=0, sticky='w', padx=(0, 8), pady=1)
        field = hud_text(parent, value, 11, color)
        field.grid(row=row, column=1, sticky='ew', pady=1)
        parent.columnconfigure(1, weight=1)
        return caption, field

    def drag_feedback(self, text):
        if text == '◇  VISION / GRIND':
            self.brand.configure(text='Vision')
            self.mode.pack(side='left', after=self.brand, padx=(6, 0))
        else:
            self.mode.pack_forget()
            hint = text.removeprefix('RELEASE TO ').removeprefix('DRAG · ')
            self.brand.configure(text=hint.capitalize())

    def show_status(self, text, color, wash):
        self.state.configure(bg=wash)
        self.dot.configure(bg=wash, fg=color)
        self.status.configure(text=text, bg=wash, fg=color)

    def open_apps(self):
        from live_dock import open_apps
        open_apps(self.app,self.apps_button)

    def follow_panels(self):
        panels=self.app.dock_panels
        panels.retile()
        if panels.active!='craft-overlay':self.live.craft_panel.retile()
        if self.live.craft_metrics:self.live.craft_metrics.retile()

    def dismiss(self):
        self.app.dock_panels.fold()
        self.close()
        self.app.show_timer()

    def save_position(self, options):
        self.tracker.platform_preferences['overlay'] = dict(options);self.app.save_quietly()
        self.follow_panels()
        big = getattr(self.tracker, 'big_drops', None)
        if big and getattr(big, 'reveals', None):big.reveals.retile()

    def update(self, data):
        protected = self.surface.protected()
        if protected != self.last_protected and self.surface.drag is None and not self.app.selecting_region:
            self.last_protected = protected
            safe = clear_position(self.surface.rect, work_area(self.surface.window), protected)
            if safe != self.surface.rect:
                self.surface.rect = safe
                geometry(self.surface.window, safe)
                self.follow_panels()
        from guild_summary import guild_summary
        quest=self.tracker.guild
        progress,note=guild_summary(quest.model.snapshot(),quest.enabled.get())
        guild_text = (progress+' · '+(quest.forecast_text() or note)) if progress != '—' else note
        if self.guild.cget('text') != guild_text:
            self.guild.configure(text=guild_text)
        craft=self.app.craft_state()
        if not self.app.grind_owns_tracking() and craft.show_on_dock(data.get('sessionActive')):
            self.mode.configure(text='CRAFT')
            self.latest_caption.configure(text='TOOL')
            if craft.remaining is None:
                stage=self.app.tool_status.snapshot()
                self.show_status('CRAFT TIMER · '+craft.phase.value.upper(), GOLD, CAUTION_WASH)
                self.value_label.configure(text='TOOL USES LEFT');self.rate_label.configure(text='TIME LEFT')
                self.value.configure(text='—');self.rate.configure(text='—')
                self.goal.configure(text=stage['title'],fg=MUTED)
                self.latest.configure(text='Show tool label and start crafting')
                self.time.configure(text='Checking durability use')
                self.pause.configure(command=self.app.read_ocr,text='SCAN TOOL')
                self.bar.coords(self.fill,0,0,0,4);self.key=None;return
            remaining=craft.remaining
            try:seconds=remaining*max(.05,float(self.app.speed.get()))
            except ValueError:seconds=remaining
            verified=craft.tool if craft.detailed else None
            visible = craft.phase is CraftPhase.TRACKING
            self.show_status('CRAFT TIMER · '+craft.phase.value.upper(),
                             TEAL if visible else GOLD, LIVE_WASH if visible else CAUTION_WASH)
            self.pause.configure(command=self.app.toggle_craft_pause,text='PAUSE CRAFT' if craft.running else 'RESUME CRAFT')
            if craft.phase is CraftPhase.FINISHED:self.pause.configure(command=self.app.read_ocr,text='SCAN TOOL')
            self.value_label.configure(text='TOOL USES LEFT');self.rate_label.configure(text='TIME LEFT')
            self.value.configure(text=f'{remaining:,.0f}');self.rate.configure(text=f'{int(seconds)//3600}:{int(seconds)//60%60:02}:{int(seconds)%60:02}')
            run=self.tracker.auto_craft.engine.run
            if run and run['tool'] != craft.session:
                run = None
            from auto_craft import families
            recipe=families()[0].get(run['family'],{}).get('name','Waiting for craft output') if run else 'Waiting for craft output'
            tool=f"{verified['name']} · {verified['current']:,}/{verified['maximum']:,} read" if verified else recipe
            self.latest.configure(text=tool[:49])
            loot = 'CRAFT opens search, packing and estimates'
            if self.options['craft_loot']:
                counts = run['counts'] if run else {}
                lead = max(counts, key=counts.get, default=None)
                loot = f'Craft loot · {lead} × {counts[lead]:,}' if lead else 'Craft loot · waiting for recorded output'
                if len(counts)>1:
                    loot += f' (+{len(counts)-1} types)'
            self.goal.configure(text=loot, fg=MUTED)
            notes={CraftPhase.TRACKING:'Tool and quest recheck while visible',CraftPhase.VERIFYING:'Checking tool · countdown is estimated',CraftPhase.ESTIMATING:'Assumes crafting continues',CraftPhase.PAUSED:'Countdown paused',CraftPhase.FINISHED:'Scan the next tool to continue'}
            self.time.configure(text=notes[craft.phase]);self.bar.coords(self.fill,0,0,0,4);self.key=None;return
        early=data.get('earlyRate') if data.get('rate') is None else None
        key = repr({k:v for k,v in data.items() if k != 'updatedAt'})
        if key == self.key:return
        self.key = key
        self.mode.configure(text='GRIND')
        self.latest_caption.configure(text='LOOT')
        self.pause.configure(command=self.live.grind.pause)
        self.value_label.configure(text='RECORDED VALUE');self.rate_label.configure(text='EST. TRASH / H' if early is not None else 'SILVER / OBSERVED H')
        status = data.get('status', 'No active run')
        badge, color, wash = ('LIVE', TEAL, LIVE_WASH) if data.get('available') else (
            ('PAUSED', GOLD, CAUTION_WASH) if data.get('sessionActive') else ('READY', VIOLET, IDLE_WASH))
        self.show_status((badge+' · '+status)[:48], color, wash)
        self.value.configure(text=compact_silver(data.get('value')));self.rate.configure(text='~'+compact_silver(early) if early is not None else compact_silver(data.get('rate')))
        unpriced = data.get('unpriced', 0)
        target = data.get('silverGoal', 0);value = data.get('value')
        if target and value is not None:
            ratio = max(0, min(1, value/target));goal = ('GOAL REACHED · ' if ratio == 1 else 'GOAL · ')+compact_silver(value)+' / '+compact_silver(target)
        elif data.get('goal'):
            ratio = data.get('progress') or 0;goal = f"{data.get('count',0)} / {data['required']} · {data['goal']}"
        else:ratio = 0;goal = 'Set a silver goal in Grind'
        if unpriced:goal = f'{unpriced} unpriced item types · partial value'
        self.goal.configure(text=goal[:53], fg=GOLD if unpriced else MUTED)
        self.bar.coords(self.fill, 0, 0, max(0, (self.width-24)*ratio), 4)
        recent = data.get('latest') or []
        self.latest.configure(text=(f"+{recent[0]['quantity']}  {recent[0]['item']}" if recent else 'Waiting for accepted loot')[:53])
        self.time.configure(text='Observed / excluded  '+data.get('time','—'))
        self.pause.configure(text='PAUSE' if data.get('available') else 'PAUSE / RESUME')

    def close(self):
        self.live.close_craft_metrics()
        self.live.craft_panel.close()
        self.surface.close();self.live.window = None;self.live.hud = None


def settings(live):
    existing = getattr(live, 'settings_window', None)
    if existing and existing.winfo_exists():existing.lift();return
    tracker = live.grind.tracker;app = tracker.app
    p = preferences(tracker.platform_preferences.get('overlay'))
    win = live.settings_window = tk.Toplevel(app.root);win.title('Vision · Overlay studio')
    win.configure(bg=INK);win.resizable(False, False)
    box = tk.Frame(win, bg=INK, padx=20, pady=16);box.pack(fill='both', expand=True)
    label(box, 'YOUR VIEW. YOUR MOMENT.', 15, VIOLET).pack(anchor='w')
    label(box, 'Drag the overlay header. Edges snap; reveals tile beside it.', 9, MUTED).pack(anchor='w', pady=(4, 12))
    variables = {}
    label(box, 'SNAP TO A CORNER', 9, TEAL).pack(anchor='w')
    variables['corner'] = tk.StringVar(value=p['corner'])
    dock_buttons = tk.Frame(box, bg=INK);dock_buttons.pack(fill='x', pady=(5,10))
    corners = []
    def choose(corner):
        variables['corner'].set(corner)
        for name, b in corners:b.configure(bg=LINE if corner==name else PANEL)
    for i, (corner, title) in enumerate([('top-left','↖ Top left'),('top-right','Top right ↗'),('bottom-left','↙ Bottom left'),('bottom-right','Bottom right ↘')]):
        b = button(dock_buttons,title,lambda value=corner:choose(value),TEAL)
        b.grid(row=i//2,column=i%2,sticky='ew',padx=3,pady=3);corners.append((corner,b))
        dock_buttons.columnconfigure(i%2,weight=1)
    choose(p['corner'])
    for key, title, values in [('density','Size',('Compact','Comfortable')),
                                ('seconds','Reveal duration (seconds)',(7,10,14))]:
        row = tk.Frame(box, bg=INK);row.pack(fill='x', pady=5)
        label(row, title, 10).pack(side='left')
        variable = tk.StringVar(value=str(p[key]));variables[key] = variable
        ttk.Combobox(row, textvariable=variable, values=values, width=17, state='readonly').pack(side='right')
    for key, title in [('locked','Lock overlay · clicks pass through to the game'), ('motion','Brief drop entrance animation'), ('sound','Play a quiet Windows notification sound'), ('craft_loot','Show recorded craft loot beside tool durability')]:
        variables[key] = tk.BooleanVar(value=p[key])
        tk.Checkbutton(box, text=title, variable=variables[key], bg=INK, fg='#f5f0ff', selectcolor=PANEL,
                       activebackground=INK, activeforeground='#f5f0ff', font=('Segoe UI',10), anchor='w').pack(fill='x', pady=4)
    label(box, 'Locked? Reopen this studio from Grind → Overlay settings.\nReveals never take keyboard focus. Sound is off by default.\nWindowed / borderless BDO recommended; exclusive fullscreen may hide overlays.', 9, MUTED, justify='left').pack(anchor='w', pady=10)
    def apply():
        updated = dict(p)
        for key, var in variables.items():updated[key] = int(var.get()) if key == 'seconds' else var.get()
        tracker.platform_preferences['overlay'] = preferences(updated);app.save_quietly()
        opened = live.window and live.window.winfo_exists()
        panel_open=live.craft_panel.surface is not None
        if opened:live.hud.close();live.open()
        if panel_open:app.show_dock_craft(toggle=False)
        if updated['locked']:app.show_timer()
        elif live.hud:live.hud.follow_panels()
        big = tracker.big_drops
        big.reveals.retile()
        win.destroy()
    row = tk.Frame(box, bg=INK);row.pack(fill='x', pady=(6, 0))
    button(row, 'SAVE SETTINGS', apply, TEAL).pack(side='right')
    button(row, 'TEST DROP', tracker.big_drops.preview, VIOLET).pack(side='left')
    def snooze():
        tracker.big_drops.reveals.snooze();win.destroy()
        app.status.set('Drop popups muted for 10 minutes. Loot and Big Drops journal still record normally.')
    button(box, 'MUTE POPUPS FOR 10 MINUTES', snooze).pack(anchor='w', pady=(8,0))

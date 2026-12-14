"""Shared activity overview and persistent rewards from accepted ledger rows."""
import time
import tkinter as tk
from tkinter import ttk
from game_overlay import accent_rail
from guild_summary import guild_summary
from overlay_layout import compact_silver


def progress_totals(rows,today):
    daily=[r for r in rows if r[1][:10]==today]
    return {'lifetime_units':sum(r[3] for r in rows),'today_units':sum(r[3] for r in daily),
            'crafted':sum(r[3] for r in daily if r[6] in ('Crafted','Rare craft')),
            'rare':sum(r[3] for r in daily if r[6] in ('Rare drop','Rare craft')),'events':len(daily)}


def ledger_totals(db,today):
    """Aggregate inside SQLite; Home need not allocate the complete loot history."""
    automatic=db.execute("SELECT 1 FROM sqlite_master WHERE name='auto_craft_members'").fetchone()
    craft_kind="(kind IN ('Crafted','Rare craft') OR id IN (SELECT loot_id FROM auto_craft_members))" if automatic else "kind IN ('Crafted','Rare craft')"
    row=db.execute(f"""SELECT COALESCE(SUM(quantity),0),
        COALESCE(SUM(CASE WHEN substr(recorded_at,1,10)=? THEN quantity ELSE 0 END),0),
        COALESCE(SUM(CASE WHEN substr(recorded_at,1,10)=? AND {craft_kind} THEN quantity ELSE 0 END),0),
        COALESCE(SUM(CASE WHEN substr(recorded_at,1,10)=? AND kind IN ('Rare drop','Rare craft') THEN quantity ELSE 0 END),0),
        COUNT(CASE WHEN substr(recorded_at,1,10)=? THEN 1 END) FROM loot""",(today,)*4).fetchone()
    return dict(zip(('lifetime_units','today_units','crafted','rare','events'),row))


def unlocks(db,units):
    """Idempotent rewards; old accepted history qualifies without replaying alerts."""
    db.execute('CREATE TABLE IF NOT EXISTS platform_achievements (key TEXT PRIMARY KEY,unlocked_at REAL NOT NULL)')
    with db:
        for goal in (100,1000,10000,100000,1000000):
            if units>=goal:db.execute('INSERT OR IGNORE INTO platform_achievements VALUES (?,?)',('units:'+str(goal),time.time()))
    return db.execute('SELECT key FROM platform_achievements ORDER BY unlocked_at,key').fetchall()


class PlatformHome:
    def __init__(self,tracker,tabs):
        self.tracker=tracker;self.app=tracker.app;c=self.app.colors;self.last_key=None
        self.last_live={};self.last_craft_snapshot={}
        self.frame=tk.Frame(tabs,bg=c['bg']);tabs.insert(0,self.frame,text='Home')
        canvas=tk.Canvas(self.frame,bg=c['bg'],highlightthickness=0,takefocus=True)
        scroll=ttk.Scrollbar(self.frame,orient='vertical',command=canvas.yview);scroll.pack(side='right',fill='y')
        canvas.configure(yscrollcommand=scroll.set);canvas.pack(fill='both',expand=True)
        content=tk.Frame(canvas,bg=c['bg'],padx=10,pady=10);window=canvas.create_window(0,0,window=content,anchor='nw')
        content.bind('<Configure>',lambda event:canvas.configure(scrollregion=canvas.bbox('all')))
        canvas.bind('<Configure>',lambda event:canvas.itemconfigure(window,width=event.width))
        canvas.bind('<Next>',lambda event:canvas.yview_scroll(1,'pages'));canvas.bind('<Prior>',lambda event:canvas.yview_scroll(-1,'pages'))
        from ui_scroll import enable_page_wheel
        enable_page_wheel(canvas)
        hero=tk.Frame(content,bg=c['panel']);hero.pack(fill='x',pady=(0,9))
        accent_rail(hero,760)
        head=tk.Frame(hero,bg=c['panel'],padx=12,pady=8);head.pack(fill='x')
        tk.Label(head,text='Live overview',bg=c['panel'],fg=c['text'],font=('Segoe UI Semibold',16)).pack(side='left')
        self.mode=tk.StringVar()
        tk.Label(head,textvariable=self.mode,bg=c['panel2'],fg=c['bright'],padx=9,pady=4,
                 font=('Segoe UI Semibold',9)).pack(side='right')
        controls=tk.Frame(content,bg=c['bg']);controls.pack(fill='x',pady=(0,8))
        for title,action in [('Scan tool + quest',self.app.rescan_tools),('Pause / resume craft',self.app.toggle_craft_pause),
                             ('Craft desk',lambda:self.app.open_activity('craft')),('Grind sessions',lambda:self.app.open_activity('grind')),
                             ('Timer settings',lambda:self.app.show_timer())]:
            self.app.text_button(controls,title,action).pack(side='left',padx=(0,5))

        cards=tk.Frame(content,bg=c['bg']);cards.pack(fill='x')
        self.states={};self.numbers={}
        for index,(key,label) in enumerate([('tool','CRAFT COUNTDOWN'),('guild','GUILD QUEST'),
                                           ('session','RECORDED SILVER'),('loot','CAPTURE HEALTH')]):
            box=tk.Frame(cards,bg=c['panel'],padx=12,pady=12,highlightthickness=1,highlightbackground=c['line'])
            box.grid(row=index//2,column=index%2,sticky='nsew',padx=4,pady=4)
            cards.columnconfigure(index%2,weight=1,uniform='live')
            tk.Label(box,text=label,bg=c['panel'],fg=c['muted'],font=('Segoe UI Semibold',9)).pack(anchor='w')
            number=self.numbers[key]=tk.StringVar()
            tk.Label(box,textvariable=number,bg=c['panel'],fg=c['teal'] if key in ('loot','session') else c['bright'],
                     font=('Segoe UI Semibold',19)).pack(anchor='w',pady=(3,2))
            value=self.states[key]=tk.StringVar()
            detail=tk.Label(box,textvariable=value,bg=c['panel'],fg=c['secondary'],wraplength=335,justify='left',font=('Segoe UI',9))
            detail.pack(anchor='w')
            box.bind('<Configure>',lambda e,field=detail:field.configure(wraplength=max(100,e.width-24)),add='+')
            if key=='guild':
                self.guild_bar=ttk.Progressbar(box,maximum=100,style='Vision.Horizontal.TProgressbar')
                self.guild_bar.pack(fill='x',pady=(7,0))
        self.recent=tk.StringVar()
        tk.Label(content,textvariable=self.recent,bg=c['panel2'],fg=c['text'],padx=12,pady=8,
                 wraplength=730,justify='left',anchor='w').pack(fill='x',pady=(8,0))
        self.metrics=tk.StringVar();tk.Label(content,textvariable=self.metrics,bg=c['bg'],fg=c['bright'],font=('Segoe UI Semibold',13)).pack(anchor='w',pady=10)
        goal=tk.Frame(content,bg=c['bg']);goal.pack(fill='x')
        tk.Label(goal,text='Daily recorded-unit goal',bg=c['bg'],fg=c['secondary']).pack(side='left')
        self.goal=tk.StringVar(value=str(tracker.platform_preferences.get('daily_goal',1000)))
        ttk.Entry(goal,textvariable=self.goal,width=10,style='Vision.TEntry').pack(side='left',padx=10)
        self.app.text_button(goal,'SAVE GOAL',self.save_goal).pack(side='left')
        self.bar=ttk.Progressbar(content,maximum=100,style='Vision.Horizontal.TProgressbar');self.bar.pack(fill='x',pady=8)
        self.goal_text=tk.StringVar();tk.Label(content,textvariable=self.goal_text,bg=c['bg'],fg=c['secondary'],wraplength=850,justify='left').pack(anchor='w')
        self.rewards=tk.StringVar();tk.Label(content,textvariable=self.rewards,bg=c['panel'],fg=c['text'],padx=12,pady=12,wraplength=850,justify='left').pack(fill='x',pady=12)
        links=tk.Frame(content,bg=c['bg']);links.pack(fill='x')
        for title,action in [('TOOL DEBUG',self.app.tool_debug.open),('QUEST DEBUG',tracker.guild.reader_view.open),('FAIRY CODEX',self.app.open_fairy),('GEAR',self.app.open_gear_planner)]:
            self.app.text_button(links,title,action).pack(side='left',padx=8)
        tk.Label(content,text='Rewards use accepted recorded items only. Quiet by design: no animations, audio or extra capture. Unknown and hidden drops never count.',bg=c['bg'],fg=c['muted'],wraplength=850,justify='left').pack(anchor='w',pady=12)
        self.refresh()

    def save_goal(self):
        try:value=int(self.goal.get().replace(',',''));self.tracker.save_goal_preferences(daily=value)
        except (ValueError,AssertionError):self.goal_text.set('Enter a goal between 1 and 100,000,000 recorded units.');return
        self.last_key=None;self.refresh()

    def refresh(self, live=None, craft_snapshot=None):
        tracker=self.tracker
        craft=self.app.craft_state()
        tool=self.app.tool_status.snapshot()
        guild=tracker.guild.model.snapshot()
        progress,note=guild_summary(guild,tracker.guild.enabled.get())
        if live is not None:
            self.last_live=live
            self.last_craft_snapshot=craft_snapshot or {}
        live=self.last_live
        craft_snapshot=self.last_craft_snapshot
        grinding=bool(live.get('sessionActive'))
        crafting=bool(craft_snapshot.get('current')) and not grinding
        value=live.get('value') if grinding else craft_snapshot.get('recordedValue') if crafting else None
        rate=live.get('rate') if grinding else craft_snapshot.get('recordedPerHour') if crafting else None
        latest=live.get('latest') if grinding else craft_snapshot.get('items') if crafting else []
        ready=bool(live.get('available') if grinding else tracker.capture_clock.available)
        health=tracker.last_result_health
        missing=sum(health.get(k,0) for k in ('holes','uncertain','unmatched'))
        metrics={'tool':self.app.count.get() if craft.remaining is not None else 'Waiting for tool',
                 'guild':progress, 'session':compact_silver(value),
                 'loot':'Lite Use' if craft.lite else 'Reading' if ready else 'Paused' if grinding else 'Waiting'}
        if grinding:
            session_detail=f"{compact_silver(rate)} / observed hour · {live.get('time','—')} observed / excluded"
            if rate is None and live.get('earlyRate') is not None:
                session_detail=f"~{compact_silver(live['earlyRate'])} / h estimated trash pace"
            if live.get('unpriced'):session_detail+=f" · {live['unpriced']} unpriced"
        elif crafting:
            session_detail=f"{craft_snapshot.get('recipe') or 'Craft output'} · {compact_silver(rate)} / observed hour"
        else:session_detail='Start a grind or verify a craft tool to see live value.'
        tool_detail=craft.phase.value
        if craft.remaining is not None:
            tool_detail+=f" · {craft.remaining:,.0f} uses left"
            if craft.tool and craft.tool.get('name'):tool_detail+=' · '+craft.tool['name']
        elif tool['title']:
            tool_detail=tool['title']
        capture_detail='Countdown only after the initial read' if craft.lite else tracker.capture_state.get()
        if missing and not craft.lite:
            capture_detail+=f' · {missing} unresolved'
        forecast=tracker.guild.forecast_text()
        values={'tool':tool_detail, 'loot':capture_detail,
                'guild':note+(' · '+forecast if forecast else ''),
                'session':session_detail}
        mode='GRIND SESSION' if grinding else 'LITE USE' if craft.lite else 'DETAILED CRAFT' if craft.detailed else 'STANDARD TRACKING'
        if self.mode.get()!=mode:self.mode.set(mode)
        percent=100 if guild['complete'] else guild['current']*100/guild['target'] if guild['target'] else 0
        if float(self.guild_bar['value'])!=percent:self.guild_bar['value']=percent
        for key,value in metrics.items():
            if self.numbers[key].get()!=value:self.numbers[key].set(value)
        for key,value in values.items():
            if self.states[key].get()!=value:self.states[key].set(value)
        recent='   ·   '.join(f"{r['item']} × {r['quantity']:,}" for r in (latest or [])[:3])
        recent=('Loot this session   '+recent) if recent else 'Loot this session   No recorded items'
        if self.recent.get()!=recent:self.recent.set(recent)
        today=time.strftime('%Y-%m-%d');revision=(self.tracker.ledger.revision,today,self.tracker.platform_preferences.get('daily_goal',1000))
        if revision==self.last_key:return
        self.last_key=revision;totals=ledger_totals(self.tracker.ledger.db,today)
        self.metrics.set(f"TODAY   {totals['today_units']:,} units · {totals['crafted']:,} crafted · {totals['rare']:,} rare")
        target=self.tracker.platform_preferences.get('daily_goal',1000);self.bar['value']=min(100,totals['today_units']/target*100)
        self.goal_text.set(f"{totals['today_units']:,} / {target:,} recorded units · "+('GOAL COMPLETE' if totals['today_units']>=target else f"{target-totals['today_units']:,} to go")+' · resets with the local day')
        awards=unlocks(self.tracker.ledger.db,totals['lifetime_units'])
        self.rewards.set('LIFETIME MILESTONES\n'+(' · '.join(f"{int(row[0].split(':')[1]):,} units unlocked" for row in awards) if awards else 'Your first milestone: 100 recorded units.'))

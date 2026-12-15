//! Win32 window for the shared native planner host.
//!
//! The window is a renderer over [`PlannerModel`]. It owns no profile handle:
//! [`PlannerSource`] runs on one background loader thread, and the message loop
//! only polls its result. All drawing is GDI on the UI thread, so the host has
//! no OCR, capture or network work on the UI thread.

use crate::UiError;
use crate::planner::{
    CP_PRESETS, CpCount, CpDetailLayout, CpField, CpFormLayout, CpPage, FocusArea, ImperialKind,
    ImperialOption, ImperialPage, ImperialSort, MarketPage, PageState, PlannerLayout, PlannerModel,
    PlannerOptions, PlannerPage, PlannerSection, PlannerSource, Rect, WorkermanRow, format_count,
    format_cp, format_heat_note, format_market_detail_time, format_market_time, format_mixed_plan,
    format_money, format_observed, format_payback, format_profit, format_recorded, format_route,
    format_silver, slot_label,
};
use std::mem::size_of;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::thread;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{
    COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM,
};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CLEARTYPE_QUALITY, CreateFontW, CreateSolidBrush, DEFAULT_CHARSET, DT_CENTER,
    DT_END_ELLIPSIS, DT_LEFT, DT_NOPREFIX, DT_RIGHT, DT_SINGLELINE, DT_VCENTER, DT_WORDBREAK,
    DeleteObject, DrawTextW, EndPaint, FONT_CLIP_PRECISION, FONT_OUTPUT_PRECISION, FillRect,
    FrameRect, GetMonitorInfoW, GetStockObject, GetTextExtentPoint32W, HDC, HFONT, HGDIOBJ,
    HMONITOR, IntersectClipRect, InvalidateRect, MONITOR_DEFAULTTONEAREST, MONITORINFO,
    MonitorFromRect, MonitorFromWindow, NULL_PEN, PAINTSTRUCT, Polygon, RestoreDC, SaveDC,
    ScreenToClient, SelectObject, SetBkMode, SetTextColor, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForSystem, GetDpiForWindow,
    SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SetFocus, VK_BACK, VK_DELETE, VK_DOWN, VK_END, VK_ESCAPE, VK_F5, VK_HOME, VK_LEFT, VK_NEXT,
    VK_PRIOR, VK_RETURN, VK_RIGHT, VK_TAB, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CW_USEDEFAULT, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GWLP_USERDATA,
    GetClientRect, GetWindowLongPtrW, GetWindowRect, IDC_ARROW, KillTimer, LoadCursorW, MINMAXINFO,
    MSG, MSG_WAIT_FOR_MULTIPLE_OBJECTS_EX_FLAGS, MsgWaitForMultipleObjectsEx, PM_REMOVE,
    PeekMessageW, PostQuitMessage, QS_ALLINPUT, RegisterClassW, SW_SHOW, SWP_NOACTIVATE,
    SWP_NOZORDER, SetForegroundWindow, SetTimer, SetWindowLongPtrW, SetWindowPos, ShowWindow,
    TranslateMessage, WINDOW_EX_STYLE, WM_CHAR, WM_CLOSE, WM_DESTROY, WM_DPICHANGED, WM_ERASEBKGND,
    WM_GETMINMAXINFO, WM_KEYDOWN, WM_KILLFOCUS, WM_LBUTTONDOWN, WM_MOUSEWHEEL, WM_PAINT, WM_QUIT,
    WM_SETFOCUS, WM_SIZE, WM_TIMER, WNDCLASSW, WS_OVERLAPPEDWINDOW,
};
use windows::core::{PCWSTR, w};

mod home;

const CLASS_NAME: PCWSTR = w!("BdoVisionPlanner");
const WINDOW_TITLE: PCWSTR = w!("BDO Vision Planner");
const TIMER_ID: usize = 1;
const MIN_WIDTH: f32 = 1024.0;
const MIN_HEIGHT: f32 = 700.0;

const COLOR_BG: COLORREF = COLORREF(0x0012_0b0d);
const COLOR_PANEL: COLORREF = COLORREF(0x001f_1317);
const COLOR_PANEL_ALT: COLORREF = COLORREF(0x0028_181d);
const COLOR_LINE: COLORREF = COLORREF(0x003f_2830);
const COLOR_TEXT: COLORREF = COLORREF(0x00f7_eaee);
const COLOR_MUTED: COLORREF = COLORREF(0x00c7_a8b1);
const COLOR_ACCENT: COLORREF = COLORREF(0x00ff_a7c9);
const COLOR_SELECTED: COLORREF = COLORREF(0x003a_1f2a);
const COLOR_FOCUS: COLORREF = COLORREF(0x008f_5b6f);
const COLOR_TEAL: COLORREF = COLORREF(0x00b8_c86c);
const COLOR_GOLD: COLORREF = COLORREF(0x0079_cfff);
const COLOR_BLUE: COLORREF = COLORREF(0x00d0_9b7a);

pub fn run(source: Arc<dyn PlannerSource>, options: PlannerOptions) -> Result<(), UiError> {
    unsafe {
        // Per-monitor awareness keeps the table and fonts physically sized on
        // scaled displays. A failure is harmless on older Windows versions.
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let instance = unsafe {
        let module = GetModuleHandleW(None)
            .map_err(|error| UiError::Windows(format!("GetModuleHandleW: {error}")))?;
        HINSTANCE(module.0)
    };
    let dpi = unsafe { GetDpiForSystem() };
    let scale = if dpi == 0 { 1.0 } else { dpi as f32 / 96.0 };
    unsafe {
        let class = WNDCLASSW {
            lpfnWndProc: Some(wnd_proc),
            hInstance: instance,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: CLASS_NAME,
            ..Default::default()
        };
        if RegisterClassW(&class) == 0 {
            return Err(UiError::Windows("RegisterClassW failed".to_owned()));
        }
    }
    let window = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            CLASS_NAME,
            WINDOW_TITLE,
            WS_OVERLAPPEDWINDOW,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            (1120.0 * scale) as i32,
            (720.0 * scale) as i32,
            None,
            None,
            Some(instance),
            None,
        )
        .map_err(|error| UiError::Windows(format!("create planner window: {error}")))?
    };
    fit_to_work_area(window);
    let window_dpi = unsafe { GetDpiForWindow(window) };
    let scale = if window_dpi == 0 {
        scale
    } else {
        window_dpi as f32 / 96.0
    };
    let running = Arc::new(AtomicBool::new(true));
    let mut app = PlannerApp {
        source,
        model: PlannerModel::default(),
        window,
        running: Arc::clone(&running),
        started_at: Instant::now(),
        run_for: options.run_for,
        scale,
        render_scale: scale,
        fonts: None,
        receiver: None,
        live_receiver: None,
        has_focus: false,
        wheel_remainder: 0,
        home_detail_scroll: 0,
        imperial_detail_scroll: 0,
        fairy_detail_scroll: 0,
        gear_detail_scroll: 0,
        workerman_detail_scroll: 0,
    };
    unsafe {
        SetWindowLongPtrW(window, GWLP_USERDATA, &mut app as *mut PlannerApp as isize);
    }
    if let Err(error) = app.start() {
        app.release();
        unsafe {
            let _ = DestroyWindow(window);
        }
        return Err(error);
    }
    app.run_loop();
    unsafe {
        if !app.window.0.is_null() {
            let _ = DestroyWindow(app.window);
        }
    }
    Ok(())
}

struct LiveRefresh {
    region: String,
    result: Result<usize, String>,
    page: Result<MarketPage, String>,
}

struct PlannerApp {
    source: Arc<dyn PlannerSource>,
    model: PlannerModel,
    window: HWND,
    running: Arc<AtomicBool>,
    started_at: Instant,
    run_for: Option<Duration>,
    scale: f32,
    render_scale: f32,
    fonts: Option<Fonts>,
    receiver: Option<Receiver<(PlannerSection, Result<PlannerPage, String>)>>,
    live_receiver: Option<Receiver<LiveRefresh>>,
    has_focus: bool,
    wheel_remainder: i16,
    home_detail_scroll: usize,
    imperial_detail_scroll: usize,
    fairy_detail_scroll: usize,
    gear_detail_scroll: usize,
    workerman_detail_scroll: usize,
}

impl PlannerApp {
    fn start(&mut self) -> Result<(), UiError> {
        self.refit(true)?;
        self.start_refresh(false);
        unsafe {
            if SetTimer(Some(self.window), TIMER_ID, 120, None) == 0 {
                return Err(UiError::Windows(
                    "could not start the planner timer".to_owned(),
                ));
            }
            let _ = ShowWindow(self.window, SW_SHOW);
            let _ = SetForegroundWindow(self.window);
            let _ = SetFocus(Some(self.window));
        }
        Ok(())
    }

    fn run_loop(&mut self) {
        let mut message = MSG::default();
        while self.running.load(Ordering::SeqCst) {
            let mut saw_message = false;
            while unsafe { PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() } {
                saw_message = true;
                if message.message == WM_QUIT {
                    self.running.store(false, Ordering::SeqCst);
                    break;
                }
                unsafe {
                    let _ = TranslateMessage(&message);
                    DispatchMessageW(&message);
                }
            }
            if self
                .run_for
                .is_some_and(|limit| self.started_at.elapsed() >= limit)
            {
                self.running.store(false, Ordering::SeqCst);
            }
            if !saw_message {
                let _ = unsafe {
                    MsgWaitForMultipleObjectsEx(
                        None,
                        200,
                        QS_ALLINPUT,
                        MSG_WAIT_FOR_MULTIPLE_OBJECTS_EX_FLAGS(0),
                    )
                };
            }
        }
    }

    /// The selected-box rail scrolls only its ingredient list. At the minimum
    /// height the rail fits two ingredients; a taller window needs no scroll.
    fn imperial_detail_max_scroll(&self, layout: &PlannerLayout) -> usize {
        if layout.detail.height >= 700.0 * self.scale {
            return 0;
        }
        self.model
            .imperial()
            .and_then(|page| self.model.selected.and_then(|index| page.rows.get(index)))
            .and_then(|row| row.craft.as_ref())
            .map(|craft| craft.ingredients.len().saturating_sub(1))
            .unwrap_or(0)
    }

    /// The Workerman rail has a fixed summary plus modeled output lines. When
    /// outputs or notes do not fit, the mouse wheel scrolls the rail instead
    /// of clipping them without a hint.
    fn workerman_detail_max_scroll(&self, layout: &PlannerLayout) -> usize {
        let Some(page) = self.model.workerman() else {
            return 0;
        };
        let Some(row) = page.selected_row(self.model.selected) else {
            return 0;
        };
        let body_height = (layout.detail.height - 84.0 * self.render_scale).max(0.0);
        workerman_detail_max_scroll_for(
            body_height,
            workerman_detail_line_count(row, page.note.is_some()),
            self.render_scale,
        )
    }

    /// Load the active view. `force` drops an in-flight read when the user
    /// switches views; a plain F5 waits for the current read to finish.
    fn start_refresh(&mut self, force: bool) {
        let section = self.model.section;
        // A cache reload that lands after a live result would overwrite the
        // fresh rows with older SQLite data. Let the live worker finish first.
        if self.live_receiver.is_some() && section == PlannerSection::Market {
            return;
        }
        if self.receiver.is_some() {
            if !force {
                return;
            }
            self.receiver = None;
        }
        let imperial_mastery = self.model.imperial_mastery;
        let market_region = self.model.market_region.clone();
        let (sender, receiver) = mpsc::channel();
        let source = Arc::clone(&self.source);
        match thread::Builder::new()
            .name("vision-planner-load".to_owned())
            .spawn(move || {
                let page = match section {
                    PlannerSection::Home => {
                        source.home().map(|page| PlannerPage::Home(Box::new(page)))
                    }
                    PlannerSection::BigDrops => source
                        .big_drops()
                        .map(|page| PlannerPage::BigDrops(Box::new(page))),
                    PlannerSection::Cp => source.cp().map(|page| PlannerPage::Cp(Box::new(page))),
                    PlannerSection::Imperial => source
                        .imperial(imperial_mastery)
                        .map(|page| PlannerPage::Imperial(Box::new(page))),
                    PlannerSection::Market => source
                        .market(market_region)
                        .map(|page| PlannerPage::Market(Box::new(page))),
                    PlannerSection::Fairy => source
                        .fairy()
                        .map(|page| PlannerPage::Fairy(Box::new(page))),
                    PlannerSection::Gear => {
                        source.gear().map(|page| PlannerPage::Gear(Box::new(page)))
                    }
                    PlannerSection::Workerman => source
                        .workerman()
                        .map(|page| PlannerPage::Workerman(Box::new(page))),
                };
                let _ = sender.send((section, page));
            }) {
            Ok(_) => {
                self.receiver = Some(receiver);
                self.model.set_loading(section);
            }
            Err(error) => {
                self.model.apply(
                    section,
                    Err(format!("Could not start the planner reader: {error}")),
                );
            }
        }
        unsafe {
            let _ = InvalidateRect(Some(self.window), None, false);
        }
    }

    fn switch_market_region(&mut self, region: &str) {
        if !self.model.select_market_region(region) {
            return;
        }
        // The old live worker may still write its region, but its UI result is
        // for the region the user just left. Drop it and load the new region.
        self.live_receiver = None;
        self.start_refresh(true);
    }

    /// Fetch live quotes for the visible cached IDs on a worker thread. The
    /// current rows stay visible while the provider lookup runs. R and Reload
    /// never call this path; they only re-read SQLite.
    fn start_live_refresh(&mut self) {
        if self.live_receiver.is_some() {
            return;
        }
        let Some(page) = self.model.market() else {
            return;
        };
        let Some(region) = page.region.clone() else {
            return;
        };
        let mut ids = page
            .rows
            .iter()
            .filter_map(|row| row.id)
            .collect::<Vec<_>>();
        ids.sort_unstable();
        ids.dedup();
        if ids.is_empty() {
            self.model
                .set_market_live_note("No cached item IDs to refresh; reload the cache first.");
            unsafe {
                let _ = InvalidateRect(Some(self.window), None, false);
            }
            return;
        }
        let count = ids.len();
        let source = Arc::clone(&self.source);
        let request_region = region.clone();
        let load_region = region.clone();
        let (sender, receiver) = mpsc::channel();
        match thread::Builder::new()
            .name("vision-market-live".to_owned())
            .spawn(move || {
                let result = source.refresh_market(request_region, ids);
                let page = source.market(Some(load_region));
                let _ = sender.send(LiveRefresh {
                    region,
                    result,
                    page,
                });
            }) {
            Ok(_) => {
                self.live_receiver = Some(receiver);
                self.model.set_market_live_note(format!(
                    "Refreshing {count} cached item quotes from Arsha…"
                ));
            }
            Err(error) => {
                self.model.set_market_live_note(format!(
                    "Could not start the live quote reader: {error}"
                ));
            }
        }
        unsafe {
            let _ = InvalidateRect(Some(self.window), None, false);
        }
    }

    /// Run one CP input transition. The page owns its draft and bounds, so the
    /// key handler only chooses the transition and repaints.
    fn with_cp_page(&mut self, edit: impl FnOnce(&mut CpPage) -> bool) -> bool {
        self.model.cp_page_mut().is_some_and(edit)
    }

    fn with_imperial_page(&mut self, edit: impl FnOnce(&mut ImperialPage) -> bool) -> bool {
        self.model.imperial_page_mut().is_some_and(edit)
    }

    fn switch_section(&mut self, section: PlannerSection) {
        if self.model.section == section {
            return;
        }
        self.model.cancel_cp_edit();
        self.model.cancel_imperial_edit();
        self.home_detail_scroll = 0;
        self.imperial_detail_scroll = 0;
        self.fairy_detail_scroll = 0;
        self.gear_detail_scroll = 0;
        self.workerman_detail_scroll = 0;
        self.model.select_section(section);
        self.receiver = None;
        self.start_refresh(true);
    }

    fn poll_refresh(&mut self) -> bool {
        enum Poll {
            Pending,
            Lost,
            Done(Box<(PlannerSection, Result<PlannerPage, String>)>),
        }
        let poll = match self.receiver.as_ref() {
            None => return false,
            Some(receiver) => match receiver.try_recv() {
                Ok(result) => Poll::Done(Box::new(result)),
                Err(TryRecvError::Empty) => Poll::Pending,
                Err(TryRecvError::Disconnected) => Poll::Lost,
            },
        };
        match poll {
            Poll::Pending => false,
            Poll::Lost => {
                self.receiver = None;
                let section = self.model.section;
                self.model.apply(
                    section,
                    Err(
                        "The planner reader stopped unexpectedly; the view is unavailable."
                            .to_owned(),
                    ),
                );
                self.trace_page(self.model.page());
                true
            }
            Poll::Done(result) => {
                self.receiver = None;
                let (section, result) = *result;
                self.model.apply(section, result);
                if section == self.model.section {
                    if section == PlannerSection::Home {
                        self.home_detail_scroll = 0;
                    }
                    if section == PlannerSection::Fairy {
                        self.fairy_detail_scroll = 0;
                    }
                    if section == PlannerSection::Gear {
                        self.gear_detail_scroll = 0;
                    }
                    if section == PlannerSection::Workerman {
                        self.workerman_detail_scroll = 0;
                    }
                    if section == PlannerSection::Imperial
                        && self.model.focus == FocusArea::ImperialMastery
                        && let Some(page) = self.model.imperial_page_mut()
                    {
                        page.begin_edit();
                    }
                    let visible = self.layout().visible_rows();
                    self.model.ensure_visible(visible);
                    self.trace_page(self.model.page());
                }
                true
            }
        }
    }

    /// Apply a finished live refresh. A result for a region the user has left
    /// is dropped; the quotes are already in the cache and the next load reads
    /// them. A failed refresh keeps the current rows and reports the error.
    fn poll_live_refresh(&mut self) -> bool {
        let poll = match self.live_receiver.as_ref() {
            None => return false,
            Some(receiver) => match receiver.try_recv() {
                Ok(result) => Some(result),
                Err(TryRecvError::Empty) => return false,
                Err(TryRecvError::Disconnected) => None,
            },
        };
        self.live_receiver = None;
        let Some(done) = poll else {
            self.model
                .set_market_live_note("The live quote reader stopped unexpectedly.");
            return true;
        };
        if self.model.section != PlannerSection::Market
            || self.model.market_region.as_deref() != Some(done.region.as_str())
        {
            return true;
        }
        let note = match &done.result {
            Ok(0) => "Live Arsha refresh returned no priced quotes; unknown prices stay unknown."
                .to_owned(),
            Ok(count) => format!("Live Arsha refresh updated {count} quotes."),
            Err(error) => format!("Live refresh failed: {error} Cached quotes unchanged."),
        };
        match done.page {
            Ok(page) => {
                self.model.apply(
                    PlannerSection::Market,
                    Ok(PlannerPage::Market(Box::new(page))),
                );
                self.model.set_market_live_note(note);
                let visible = self.layout().visible_rows();
                self.model.ensure_visible(visible);
                self.trace_page(self.model.page());
            }
            Err(error) => {
                self.model
                    .set_market_live_note(format!("{note} The cache reload also failed: {error}"));
            }
        }
        true
    }

    /// The `--run-for-ms` diagnostic mode prints one compact summary after each
    /// active-view load. A smoke test can then check the loaded values without
    /// reading GDI pixels. A normal planner run stays quiet.
    fn trace_page(&self, page: &PlannerPage) {
        if self.run_for.is_some() {
            println!("planner: page {}", page.diagnostic_summary());
        }
    }

    fn release(&mut self) {
        unsafe {
            let _ = KillTimer(Some(self.window), TIMER_ID);
        }
        self.receiver = None;
        self.live_receiver = None;
        if let Some(mut fonts) = self.fonts.take() {
            fonts.delete();
        }
        self.window = HWND::default();
    }

    /// Keep the whole 1024 × 700 design visible inside the work area. The DPI
    /// scale is the starting point; on a small or heavily scaled display the
    /// design scales down instead of clipping the footer and detail rail.
    fn effective_scale(&self) -> f32 {
        let mut area = RECT::default();
        if unsafe { GetClientRect(self.window, &mut area) }.is_err()
            || area.right <= 0
            || area.bottom <= 0
        {
            return self.scale;
        }
        let fit = (area.right as f32 / (MIN_WIDTH * self.scale))
            .min(area.bottom as f32 / (MIN_HEIGHT * self.scale))
            .min(1.0);
        (self.scale * fit).max(0.75)
    }

    fn refit(&mut self, force: bool) -> Result<(), UiError> {
        let next = self.effective_scale();
        if !force && (next - self.render_scale).abs() < 0.01 {
            return Ok(());
        }
        let Some(fonts) = Fonts::new(next) else {
            if force {
                return Err(UiError::Windows(
                    "could not create planner fonts".to_owned(),
                ));
            }
            return Ok(());
        };
        if let Some(mut old) = self.fonts.take() {
            old.delete();
        }
        self.fonts = Some(fonts);
        self.render_scale = next;
        Ok(())
    }

    fn layout(&self) -> PlannerLayout {
        let mut area = RECT::default();
        let _ = unsafe { GetClientRect(self.window, &mut area) };
        PlannerLayout::for_page(
            area.right as f32,
            area.bottom as f32,
            self.render_scale,
            self.model.section == PlannerSection::Cp,
        )
    }

    fn paint(&self) {
        unsafe {
            let mut paint = PAINTSTRUCT::default();
            let dc = BeginPaint(self.window, &mut paint);
            let Some(fonts) = self.fonts.as_ref() else {
                let _ = EndPaint(self.window, &paint);
                return;
            };
            let layout = self.layout();
            let painter = Painter { dc, fonts };
            let _ = SetBkMode(dc, TRANSPARENT);
            let mut client = RECT::default();
            let _ = GetClientRect(self.window, &mut client);
            painter.fill(
                Rect::new(0.0, 0.0, client.right as f32, client.bottom as f32),
                COLOR_BG,
            );
            painter.fill(layout.nav, COLOR_PANEL);
            painter.fill(layout.header, COLOR_BG);
            painter.fill(layout.footer, COLOR_BG);
            self.paint_nav(&painter, &layout);
            self.paint_header(&painter, &layout);
            self.paint_summary(&painter, &layout);
            if matches!(self.model.page(), PlannerPage::Cp(_)) {
                self.paint_cp_form(&painter, &layout);
            }
            if matches!(self.model.page(), PlannerPage::Imperial(_)) {
                self.paint_imperial_controls(&painter, &layout);
            }
            if matches!(self.model.page(), PlannerPage::Market(_)) {
                self.paint_market_controls(&painter, &layout);
            }
            self.paint_table(&painter, &layout);
            self.paint_detail(&painter, &layout);
            self.paint_footer(&painter, &layout);
            let _ = EndPaint(self.window, &paint);
        }
    }

    fn paint_nav(&self, painter: &Painter<'_>, layout: &PlannerLayout) {
        let scale = self.render_scale;
        painter.text(
            "BDO\nVISION",
            Rect::new(
                layout.nav.x + 20.0 * scale,
                layout.nav.y + 24.0 * scale,
                layout.nav.width - 40.0 * scale,
                58.0 * scale,
            ),
            COLOR_TEXT,
            painter.fonts.title,
            DT_LEFT | DT_NOPREFIX | DT_WORDBREAK,
        );
        painter.text(
            "NATIVE PLANNER",
            Rect::new(
                layout.nav.x + 20.0 * scale,
                layout.nav.y + 88.0 * scale,
                layout.nav.width - 40.0 * scale,
                18.0 * scale,
            ),
            COLOR_MUTED,
            painter.fonts.small,
            DT_LEFT | DT_SINGLELINE | DT_NOPREFIX,
        );
        for section in PlannerSection::ALL {
            let item = layout.nav_item(section);
            if self.model.section == section {
                painter.fill(item, COLOR_SELECTED);
                painter.fill(
                    Rect::new(item.x, item.y, 3.0 * scale, item.height),
                    COLOR_ACCENT,
                );
            }
            painter.text(
                section.label(),
                Rect::new(
                    item.x + 16.0 * scale,
                    item.y,
                    item.width - 24.0 * scale,
                    item.height,
                ),
                COLOR_TEXT,
                painter.fonts.body,
                DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
            );
            if self.has_focus
                && self.model.focus == FocusArea::Navigation
                && self.model.section == section
            {
                painter.frame(item, COLOR_FOCUS);
            }
        }
        let last_item = layout.nav_item(PlannerSection::Workerman);
        let hint_top = (layout.nav.bottom() - 112.0 * scale).max(last_item.bottom());
        painter.text(
            "LOCAL PREVIEW",
            Rect::new(
                layout.nav.x + 20.0 * scale,
                hint_top,
                layout.nav.width - 40.0 * scale,
                16.0 * scale,
            ),
            COLOR_ACCENT,
            painter.fonts.small,
            DT_LEFT | DT_SINGLELINE | DT_NOPREFIX,
        );
        painter.text(
            "Home summarizes the ledger.\nBig Drops reads the ledger.\nCP, Imperial and Market stay\nlocal; Fairy, Gear and Workerman read local data.",
            Rect::new(
                layout.nav.x + 20.0 * scale,
                hint_top + 22.0 * scale,
                layout.nav.width - 40.0 * scale,
                66.0 * scale,
            ),
            COLOR_MUTED,
            painter.fonts.small,
            DT_LEFT | DT_NOPREFIX | DT_WORDBREAK,
        );
    }

    fn paint_header(&self, painter: &Painter<'_>, layout: &PlannerLayout) {
        let scale = self.render_scale;
        let (title, subtitle, badge, badge_color) = match self.model.page() {
            PlannerPage::Home(page) => (
                "Home",
                "Read-only snapshot of accepted loot, saved sessions and reader settings.",
                match page.state {
                    PageState::Loading => "LOADING".to_owned(),
                    PageState::Unavailable(_) => "SNAPSHOT UNAVAILABLE".to_owned(),
                    PageState::Ready => "READ-ONLY".to_owned(),
                },
                if page.state.is_ready() {
                    COLOR_TEAL
                } else {
                    COLOR_GOLD
                },
            ),
            PlannerPage::BigDrops(_) => (
                "Big Drops",
                "Accepted recorded loot from this local profile. No game capture.",
                "READ-ONLY".to_owned(),
                COLOR_ACCENT,
            ),
            PlannerPage::Cp(page) => {
                let badge = if page.is_edited() {
                    "EDITED · LOCAL"
                } else {
                    "READ-ONLY IMPORT"
                }
                .to_owned();
                let subtitle = if page.example {
                    "Browser example — edit the target or counts below."
                } else if page.is_edited() {
                    "Edited from the imported plan — not saved."
                } else {
                    "Imported plan — edit the target or counts below."
                };
                (
                    "CP Intelligence",
                    subtitle,
                    badge,
                    if page.is_edited() {
                        COLOR_GOLD
                    } else {
                        COLOR_ACCENT
                    },
                )
            }
            PlannerPage::Imperial(page) => (
                "Imperial",
                "Cached exact prices, whole-box rankings and potential daily totals.",
                page.quote_badge(),
                if page.quote_error.is_some() {
                    COLOR_GOLD
                } else if page.quote_count == 0 {
                    COLOR_MUTED
                } else {
                    COLOR_TEAL
                },
            ),
            PlannerPage::Market(page) => (
                "Market",
                "Cached quotes. Reload is local; live refresh asks Arsha. Unknown prices stay visible.",
                page.header_badge(),
                if page.region.is_some() && page.saved_region != page.region {
                    COLOR_GOLD
                } else if page.region.is_some() {
                    COLOR_TEAL
                } else {
                    COLOR_MUTED
                },
            ),
            PlannerPage::Fairy(page) => (
                "Fairy Codex",
                "Bundled catalog and recorded observations. Not ownership; no vault write.",
                match page.state {
                    PageState::Unavailable(_) => "CATALOG UNAVAILABLE".to_owned(),
                    _ => "READ-ONLY CATALOG".to_owned(),
                },
                if page.state.is_ready() {
                    COLOR_TEAL
                } else {
                    COLOR_GOLD
                },
            ),
            PlannerPage::Gear(page) => (
                "Gear Studio",
                "Imported builds, current and target slots. Read-only; no profile write.",
                match page.state {
                    PageState::Unavailable(_) => "GEAR UNAVAILABLE".to_owned(),
                    _ => "READ-ONLY IMPORT".to_owned(),
                },
                if page.state.is_ready() {
                    COLOR_TEAL
                } else {
                    COLOR_GOLD
                },
            ),
            PlannerPage::Workerman(page) => (
                "Workerman",
                "Cached public reference and modeled worker income. No network or profile write.",
                match page.state {
                    PageState::Unavailable(_) => "CACHE UNAVAILABLE".to_owned(),
                    _ => "CACHED MODEL".to_owned(),
                },
                if page.state.is_ready() {
                    COLOR_TEAL
                } else {
                    COLOR_GOLD
                },
            ),
        };
        painter.text(
            title,
            Rect::new(
                layout.header.x,
                layout.header.y,
                layout.header.width - 150.0 * scale,
                38.0 * scale,
            ),
            COLOR_TEXT,
            painter.fonts.heading,
            DT_LEFT | DT_SINGLELINE | DT_NOPREFIX,
        );
        painter.text(
            subtitle,
            Rect::new(
                layout.header.x,
                layout.header.y + 42.0 * scale,
                layout.header.width - 150.0 * scale,
                22.0 * scale,
            ),
            COLOR_MUTED,
            painter.fonts.body,
            DT_LEFT | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
        );
        if let PlannerPage::Cp(page) = self.model.page() {
            painter.text(
                &page.quote_note(),
                Rect::new(
                    layout.header.x,
                    layout.header.y + 68.0 * scale,
                    layout.header.width - 150.0 * scale,
                    16.0 * scale,
                ),
                if page.quote_error.is_some() {
                    COLOR_GOLD
                } else if page.quote_region.is_some() {
                    COLOR_TEAL
                } else {
                    COLOR_MUTED
                },
                painter.fonts.small,
                DT_LEFT | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
            );
        }
        painter.text(
            &badge,
            Rect::new(
                layout.header.right() - 150.0 * scale,
                layout.header.y + 4.0 * scale,
                150.0 * scale,
                20.0 * scale,
            ),
            badge_color,
            painter.fonts.small,
            DT_RIGHT | DT_SINGLELINE | DT_NOPREFIX,
        );
    }

    fn paint_imperial_controls(&self, painter: &Painter<'_>, layout: &PlannerLayout) {
        let Some(page) = self.model.imperial() else {
            return;
        };
        let scale = self.render_scale;
        let form = layout.imperial_controls;
        let chip = |area: Rect, active: bool, label: &str, color: COLORREF| {
            painter.fill(area, if active { COLOR_SELECTED } else { COLOR_PANEL });
            painter.frame(area, if active { color } else { COLOR_LINE });
            painter.text(
                label,
                Rect::new(
                    area.x + 8.0 * scale,
                    area.y,
                    (area.width - 16.0 * scale).max(0.0),
                    area.height,
                ),
                if active { color } else { COLOR_MUTED },
                painter.fonts.small,
                DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS,
            );
        };
        chip(
            form.cooking,
            page.kind == ImperialKind::Cooking,
            "COOKING",
            COLOR_ACCENT,
        );
        chip(
            form.alchemy,
            page.kind == ImperialKind::Alchemy,
            "ALCHEMY",
            COLOR_ACCENT,
        );
        chip(form.guru, page.guru_only, "GURU ONLY", COLOR_GOLD);
        chip(
            form.sort,
            true,
            match page.sort {
                ImperialSort::Buy => "SORT · BUY",
                ImperialSort::Craft => "SORT · CRAFT",
            },
            COLOR_TEAL,
        );
        painter.text(
            "MASTERY",
            form.mastery_label,
            COLOR_MUTED,
            painter.fonts.small,
            DT_RIGHT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
        );
        painter.fill(form.mastery, COLOR_PANEL_ALT);
        painter.frame(
            form.mastery,
            if self.has_focus && self.model.focus == FocusArea::ImperialMastery {
                COLOR_FOCUS
            } else {
                COLOR_LINE
            },
        );
        let mastery = page
            .edit
            .as_ref()
            .map(|edit| edit.text.clone())
            .unwrap_or_else(|| page.mastery.to_string());
        painter.text(
            if mastery.is_empty() { "—" } else { &mastery },
            Rect::new(
                form.mastery.x + 8.0 * scale,
                form.mastery.y,
                (form.mastery.width - 16.0 * scale).max(0.0),
                form.mastery.height,
            ),
            if page.edit.as_ref().is_some_and(|edit| edit.rejected) {
                COLOR_GOLD
            } else {
                COLOR_TEXT
            },
            painter.fonts.small,
            DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
        );
        let note = Rect::new(
            form.mastery.right() + 12.0 * scale,
            form.mastery.y,
            (layout.header.right() - form.mastery.right() - 12.0 * scale).max(0.0),
            form.mastery.height,
        );
        let note_text = match page.daily_boxes {
            Some(boxes) if layout.header.width < 1000.0 * scale => {
                format!("{boxes} boxes/day possible")
            }
            Some(boxes) => {
                format!("{boxes} boxes/day possible · actual deliveries not recorded")
            }
            None => "CP unknown · potential daily total unknown".to_owned(),
        };
        painter.text(
            &note_text,
            note,
            COLOR_MUTED,
            painter.fonts.small,
            DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS,
        );
    }

    fn paint_market_controls(&self, painter: &Painter<'_>, layout: &PlannerLayout) {
        let Some(page) = self.model.market() else {
            return;
        };
        let scale = self.render_scale;
        let form = layout.market_controls;
        let chip = |area: Rect, active: bool, label: &str, color: COLORREF| {
            painter.fill(area, if active { COLOR_SELECTED } else { COLOR_PANEL });
            painter.frame(area, if active { color } else { COLOR_LINE });
            painter.text(
                label,
                Rect::new(
                    area.x + 6.0 * scale,
                    area.y,
                    (area.width - 12.0 * scale).max(0.0),
                    area.height,
                ),
                if active { color } else { COLOR_MUTED },
                painter.fonts.small,
                DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS,
            );
        };
        chip(
            form.na,
            page.region.as_deref() == Some("NA"),
            "NA",
            COLOR_ACCENT,
        );
        chip(
            form.eu,
            page.region.as_deref() == Some("EU"),
            "EU",
            COLOR_ACCENT,
        );
        chip(form.reload, false, "RELOAD CACHE", COLOR_TEAL);
        chip(
            form.live,
            self.live_receiver.is_some(),
            if self.live_receiver.is_some() {
                "REFRESHING…"
            } else {
                "REFRESH QUOTES"
            },
            COLOR_GOLD,
        );
        painter.text(
            "Reload: cache only · Live: Arsha",
            Rect::new(
                form.live.right() + 12.0 * scale,
                form.live.y,
                (layout.header.right() - form.live.right() - 12.0 * scale).max(0.0),
                form.live.height,
            ),
            COLOR_MUTED,
            painter.fonts.small,
            DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS,
        );
    }

    fn paint_summary(&self, painter: &Painter<'_>, layout: &PlannerLayout) {
        if matches!(self.model.page(), PlannerPage::Home(_)) {
            self.paint_home_summary(painter, layout);
            return;
        }
        if let PlannerPage::Market(page) = self.model.page() {
            let scale = self.render_scale;
            let cards = [
                (
                    "CACHED REGION".to_owned(),
                    page.region.clone().unwrap_or_else(|| "—".to_owned()),
                ),
                (
                    "PRICED ITEMS".to_owned(),
                    format_count(Some(page.priced_count() as i64)),
                ),
                (
                    "UNKNOWN PRICE".to_owned(),
                    format_count(Some(page.unknown_count() as i64)),
                ),
            ];
            for (index, (label, value)) in cards.iter().enumerate() {
                let card = layout.summary[index];
                painter.fill(card, COLOR_PANEL);
                painter.fill(
                    Rect::new(card.x, card.y, 3.0 * scale, card.height),
                    if index == 2 { COLOR_GOLD } else { COLOR_ACCENT },
                );
                painter.text(
                    label,
                    Rect::new(
                        card.x + 16.0 * scale,
                        card.y + 9.0 * scale,
                        card.width - 28.0 * scale,
                        14.0 * scale,
                    ),
                    COLOR_MUTED,
                    painter.fonts.small,
                    DT_LEFT | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
                );
                painter.text(
                    value,
                    Rect::new(
                        card.x + 16.0 * scale,
                        card.y + 26.0 * scale,
                        card.width - 28.0 * scale,
                        28.0 * scale,
                    ),
                    COLOR_TEXT,
                    painter.fonts.heading,
                    DT_LEFT | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
                );
                if index == 0 {
                    painter.text(
                        &match (&page.saved_region, &page.region) {
                            (Some(saved), Some(region)) if saved != region => {
                                format!("Profile region {saved}")
                            }
                            (Some(saved), _) => format!("Profile region {saved}"),
                            (None, _) => "Saved region unknown".to_owned(),
                        },
                        Rect::new(
                            card.x + 16.0 * scale,
                            card.y + 58.0 * scale,
                            card.width - 28.0 * scale,
                            13.0 * scale,
                        ),
                        COLOR_MUTED,
                        painter.fonts.small,
                        DT_LEFT | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
                    );
                }
            }
            return;
        }
        if let PlannerPage::Imperial(page) = self.model.page() {
            self.paint_imperial_summary(painter, layout, page);
            return;
        }
        if let PlannerPage::Workerman(page) = self.model.page() {
            let scale = self.render_scale;
            let row = page.selected_row(self.model.selected);
            let cards = [
                (
                    "CP TARGET".to_owned(),
                    format_count(
                        page.target
                            .or_else(|| row.and_then(|row| row.minimum_target)),
                    ),
                ),
                (
                    "NET / DAY".to_owned(),
                    format_money(row.and_then(|row| row.effective_per_day)),
                ),
                (
                    "PAYBACK".to_owned(),
                    row.and_then(|row| row.break_even_days)
                        .map(|days| format!("{days:.1} days"))
                        .unwrap_or_else(|| "—".to_owned()),
                ),
            ];
            for (index, (label, value)) in cards.iter().enumerate() {
                let card = layout.summary[index];
                painter.fill(card, COLOR_PANEL);
                painter.fill(
                    Rect::new(card.x, card.y, 3.0 * scale, card.height),
                    if index == 2 { COLOR_GOLD } else { COLOR_ACCENT },
                );
                painter.text(
                    label,
                    Rect::new(
                        card.x + 16.0 * scale,
                        card.y + 9.0 * scale,
                        card.width - 28.0 * scale,
                        14.0 * scale,
                    ),
                    COLOR_MUTED,
                    painter.fonts.small,
                    DT_LEFT | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
                );
                painter.text(
                    value,
                    Rect::new(
                        card.x + 16.0 * scale,
                        card.y + 26.0 * scale,
                        card.width - 28.0 * scale,
                        28.0 * scale,
                    ),
                    COLOR_TEXT,
                    painter.fonts.heading,
                    DT_LEFT | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
                );
            }
            return;
        }
        let scale = self.render_scale;
        let cards: [(String, String); 3] = match self.model.page() {
            PlannerPage::BigDrops(page) => {
                let (label, value) = match page.heat.as_ref() {
                    Some(heat) => (format!("HEAT · {}/100", heat.score), heat.title.clone()),
                    None => ("HEAT".to_owned(), "—".to_owned()),
                };
                [
                    (label, value),
                    (
                        "LIFETIME EVENTS".to_owned(),
                        format_count(page.lifetime_events),
                    ),
                    (
                        "LIFETIME UNITS".to_owned(),
                        format_count(page.lifetime_units),
                    ),
                ]
            }
            PlannerPage::Cp(page) => {
                let labels = if page.example {
                    ["EXAMPLE CP", "EXAMPLE TARGET", "EXAMPLE TO TARGET"]
                } else {
                    ["CURRENT CP", "TARGET CP", "CP TO TARGET"]
                };
                [
                    (labels[0].to_owned(), format_cp(page.cp, page.percent)),
                    (labels[1].to_owned(), format_count(page.target)),
                    (labels[2].to_owned(), format_count(page.remaining())),
                ]
            }
            PlannerPage::Fairy(page) => [
                (
                    "TREASURES".to_owned(),
                    format_count(Some(page.treasures.len() as i64)),
                ),
                (
                    "CATALOG PARTS".to_owned(),
                    format_count(Some(page.parts_count() as i64)),
                ),
                (
                    "RECORDED UNITS".to_owned(),
                    if page.recorded.is_empty() {
                        "—".to_owned()
                    } else {
                        format_count(Some(page.recorded_units()))
                    },
                ),
            ],
            PlannerPage::Gear(page) => [
                (
                    "BUILDS".to_owned(),
                    format_count(Some(page.builds.len() as i64)),
                ),
                (
                    "ACTIVE".to_owned(),
                    page.active_build()
                        .map(|build| build.name.clone())
                        .unwrap_or_else(|| "—".to_owned()),
                ),
                (
                    "SLOTS".to_owned(),
                    format_count(Some(page.slot_count() as i64)),
                ),
            ],
            PlannerPage::Home(_)
            | PlannerPage::Imperial(_)
            | PlannerPage::Market(_)
            | PlannerPage::Workerman(_) => {
                unreachable!("handled above")
            }
        };
        for (index, (label, value)) in cards.iter().enumerate() {
            let card = layout.summary[index];
            painter.fill(card, COLOR_PANEL);
            painter.fill(
                Rect::new(card.x, card.y, 3.0 * scale, card.height),
                if index == 2 { COLOR_GOLD } else { COLOR_ACCENT },
            );
            painter.text(
                label,
                Rect::new(
                    card.x + 16.0 * scale,
                    card.y + 9.0 * scale,
                    card.width - 28.0 * scale,
                    14.0 * scale,
                ),
                COLOR_MUTED,
                painter.fonts.small,
                DT_LEFT | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
            );
            painter.text(
                value,
                Rect::new(
                    card.x + 16.0 * scale,
                    card.y + 26.0 * scale,
                    card.width - 28.0 * scale,
                    28.0 * scale,
                ),
                COLOR_TEXT,
                if index == 2 {
                    painter.fonts.body
                } else {
                    painter.fonts.heading
                },
                DT_LEFT | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
            );
            if index == 0
                && let PlannerPage::BigDrops(page) = self.model.page()
                && let Some(heat) = page.heat.as_ref()
            {
                painter.text(
                    &format_heat_note(heat),
                    Rect::new(
                        card.x + 16.0 * scale,
                        card.y + 55.0 * scale,
                        card.width - 28.0 * scale,
                        13.0 * scale,
                    ),
                    COLOR_MUTED,
                    painter.fonts.small,
                    DT_LEFT | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
                );
                let track = Rect::new(
                    card.x + 16.0 * scale,
                    card.bottom() - 6.0 * scale,
                    card.width - 32.0 * scale,
                    3.0 * scale,
                );
                painter.fill(track, COLOR_LINE);
                let width = track.width * heat.score as f32 / 100.0;
                painter.fill(
                    Rect::new(
                        track.x,
                        track.y,
                        width.max(0.0).min(track.width),
                        track.height,
                    ),
                    if heat.on_fire {
                        COLOR_GOLD
                    } else {
                        COLOR_ACCENT
                    },
                );
            }
        }
    }

    /// Four recommendations: buy, buy in stock, craft, craft in stock. Each
    /// card names the box and its per-box profit; the second line is the whole
    /// possible daily total, or "daily unknown" without an imported CP.
    fn paint_imperial_summary(
        &self,
        painter: &Painter<'_>,
        layout: &PlannerLayout,
        page: &ImperialPage,
    ) {
        let scale = self.render_scale;
        let gap = 12.0 * scale;
        let left = layout.summary[0].x;
        let right = layout.summary[2].right();
        let width = ((right - left - 3.0 * gap) / 4.0).max(0.0);
        let y = layout.summary[0].y;
        let height = layout.summary[0].height;
        let picks = [
            ("BEST BUY & PACK", page.best_buy(), COLOR_ACCENT),
            ("BEST BUY · IN STOCK", page.best_buy_in_stock(), COLOR_TEAL),
            ("BEST CRAFT & PACK", page.best_craft(), COLOR_GOLD),
            (
                "BEST CRAFT · IN STOCK",
                page.best_craft_in_stock(),
                COLOR_BLUE,
            ),
        ];
        for (index, (label, pick, color)) in picks.into_iter().enumerate() {
            let card = Rect::new(left + index as f32 * (width + gap), y, width, height);
            painter.fill(card, COLOR_PANEL);
            painter.fill(Rect::new(card.x, card.y, 3.0 * scale, card.height), color);
            painter.text(
                label,
                Rect::new(
                    card.x + 12.0 * scale,
                    card.y + 8.0 * scale,
                    (card.width - 22.0 * scale).max(0.0),
                    13.0 * scale,
                ),
                color,
                painter.fonts.small,
                DT_LEFT | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
            );
            let Some(pick) = pick else {
                painter.text(
                    "No fully priced option",
                    Rect::new(
                        card.x + 12.0 * scale,
                        card.y + 26.0 * scale,
                        (card.width - 22.0 * scale).max(0.0),
                        34.0 * scale,
                    ),
                    COLOR_MUTED,
                    painter.fonts.small,
                    DT_LEFT | DT_NOPREFIX | DT_WORDBREAK | DT_END_ELLIPSIS,
                );
                continue;
            };
            let narrow = card.width < 260.0 * scale;
            painter.text(
                &pick.name,
                Rect::new(
                    card.x + 12.0 * scale,
                    card.y + (if narrow { 22.0 } else { 24.0 }) * scale,
                    (card.width - 22.0 * scale).max(0.0),
                    (if narrow { 28.0 } else { 22.0 }) * scale,
                ),
                COLOR_TEXT,
                if narrow {
                    painter.fonts.small
                } else {
                    painter.fonts.body
                },
                if narrow {
                    DT_LEFT | DT_NOPREFIX | DT_WORDBREAK
                } else {
                    DT_LEFT | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS
                },
            );
            let per_box = format_profit(pick.profit_per_box());
            let total = match page.daily_boxes {
                Some(0) => "0 boxes/day".to_owned(),
                Some(boxes) => format!(
                    "{} potential · {boxes} boxes",
                    format_profit(page.potential_total(pick))
                ),
                None => format!("{per_box} / box · daily unknown"),
            };
            painter.text(
                &if pick.profit.is_some_and(|profit| profit < 0.0) {
                    format!("{per_box} / box · least loss")
                } else {
                    format!("{per_box} / box")
                },
                Rect::new(
                    card.x + 12.0 * scale,
                    card.y + (if narrow { 52.0 } else { 48.0 }) * scale,
                    (card.width - 22.0 * scale).max(0.0),
                    13.0 * scale,
                ),
                if pick.profit.is_some_and(|profit| profit < 0.0) {
                    COLOR_GOLD
                } else {
                    COLOR_TEAL
                },
                painter.fonts.small,
                DT_LEFT | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
            );
            painter.text(
                &total,
                Rect::new(
                    card.x + 12.0 * scale,
                    card.y + (if narrow { 68.0 } else { 64.0 }) * scale,
                    (card.width - 22.0 * scale).max(0.0),
                    12.0 * scale,
                ),
                COLOR_MUTED,
                painter.fonts.small,
                DT_LEFT | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
            );
        }
    }

    /// The CP input strip. Every field is painted from the page model, so a
    /// missing value is an empty/dash field and a draft is visible before it is
    /// applied. No price is painted here.
    fn paint_cp_form(&self, painter: &Painter<'_>, layout: &PlannerLayout) {
        let Some(form) = layout.cp_form.as_ref() else {
            return;
        };
        let Some(page) = self.model.cp() else {
            return;
        };
        let scale = self.render_scale;
        painter.fill(form.area, COLOR_PANEL);
        painter.fill(
            Rect::new(form.area.x, form.area.y, form.area.width, 1.0 * scale),
            COLOR_LINE,
        );
        if !page.state.is_ready() {
            let message = match page.state {
                PageState::Loading => "Reading the imported CP plan…",
                PageState::Unavailable(_) => "Load a CP plan to edit its target and counts.",
                PageState::Ready => "",
            };
            painter.text(
                message,
                Rect::new(
                    form.area.x + 14.0 * scale,
                    form.area.y,
                    (form.area.width - 28.0 * scale).max(0.0),
                    form.area.height,
                ),
                COLOR_MUTED,
                painter.fonts.body,
                DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS,
            );
            return;
        }
        painter.text(
            "TARGET CP",
            Rect::new(
                form.area.x + 14.0 * scale,
                form.target_field.y,
                92.0 * scale,
                form.target_field.height,
            ),
            COLOR_MUTED,
            painter.fonts.small,
            DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
        );
        self.paint_cp_field(painter, page, CpField::Target, form.target_field);
        for (index, preset) in form.presets.iter().enumerate() {
            let target = CP_PRESETS[index];
            let active = page.target == Some(target);
            painter.fill(
                *preset,
                if active {
                    COLOR_SELECTED
                } else {
                    COLOR_PANEL_ALT
                },
            );
            painter.frame(*preset, if active { COLOR_ACCENT } else { COLOR_LINE });
            painter.text(
                &target.to_string(),
                *preset,
                if active { COLOR_ACCENT } else { COLOR_TEXT },
                painter.fonts.small,
                DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
            );
        }
        for index in 0..form.count_fields.len() {
            let Some(row) = page.counts.get(index) else {
                continue;
            };
            painter.text(
                &row.name,
                form.count_labels[index],
                COLOR_MUTED,
                painter.fonts.small,
                DT_RIGHT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS,
            );
            self.paint_cp_field(
                painter,
                page,
                CpField::Count(index),
                form.count_fields[index],
            );
        }
        self.paint_cp_progress(painter, page, form);
    }

    /// The target line under the CP inputs. It shows the exact CP position and
    /// the remaining whole-bundle cost. A missing CP, percent, target or curve
    /// leaves the affected half unknown; the bar is drawn only for known CP
    /// progress.
    fn paint_cp_progress(&self, painter: &Painter<'_>, page: &CpPage, form: &CpFormLayout) {
        let text = form.progress_text;
        let left_width = text.width * 0.58;
        let right_width = (text.width - left_width).max(0.0);
        let left = match (page.cp, page.percent, page.target) {
            (Some(cp), Some(percent), Some(target)) => {
                let current = cp as f64 + percent / 100.0;
                format!(
                    "{} PROGRESS · {current:.2} / {target} CP · {} left",
                    if page.example { "EXAMPLE" } else { "TARGET" },
                    format_count(page.remaining())
                )
            }
            _ => "TARGET PROGRESS · —".to_owned(),
        };
        let plan = page.required_xp().zip(page.required_batches());
        let right = match plan {
            Some((xp, bundles)) => format!(
                "{xp:.2} EXP · {} whole bundles",
                format_count(Some(bundles))
            ),
            None => "Plan unavailable".to_owned(),
        };
        painter.text(
            &left,
            Rect::new(text.x, text.y, left_width, text.height),
            COLOR_MUTED,
            painter.fonts.small,
            DT_LEFT | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
        );
        painter.text(
            &right,
            Rect::new(text.x + left_width, text.y, right_width, text.height),
            if plan.is_some() {
                COLOR_TEXT
            } else {
                COLOR_MUTED
            },
            painter.fonts.small,
            DT_RIGHT | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
        );
        painter.fill(form.progress, COLOR_LINE);
        if let Some(fraction) = page.target_progress() {
            let width = (form.progress.width * fraction as f32).max(0.0);
            painter.fill(
                Rect::new(
                    form.progress.x,
                    form.progress.y,
                    width.min(form.progress.width),
                    form.progress.height,
                ),
                COLOR_ACCENT,
            );
        }
    }

    fn paint_cp_field(&self, painter: &Painter<'_>, page: &CpPage, field: CpField, area: Rect) {
        let scale = self.render_scale;
        let focused = self.has_focus && self.model.focus == FocusArea::CpInput(field);
        let edit = page.edit.as_ref().filter(|edit| edit.field == field);
        let rejected = edit.is_some_and(|edit| edit.rejected);
        painter.fill(area, COLOR_PANEL_ALT);
        painter.frame(
            area,
            if rejected {
                COLOR_GOLD
            } else if focused {
                COLOR_FOCUS
            } else {
                COLOR_LINE
            },
        );
        let text = match edit {
            Some(edit) => edit.text.clone(),
            None => format_count(page.value(field)),
        };
        let color = if page.value(field).is_none() && edit.is_none() {
            COLOR_MUTED
        } else {
            COLOR_TEXT
        };
        painter.text(
            &text,
            Rect::new(
                area.x + 8.0 * scale,
                area.y,
                (area.width - 16.0 * scale).max(0.0),
                area.height,
            ),
            color,
            painter.fonts.small,
            DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS,
        );
        if let Some(edit) = edit
            && focused
        {
            let prefix = &edit.text[..edit.caret.min(edit.text.len())];
            let width = painter.text_width(prefix, painter.fonts.small) as f32;
            let caret_x = (area.x + 8.0 * scale + width).min(area.right() - 4.0 * scale);
            painter.fill(
                Rect::new(
                    caret_x,
                    area.y + 5.0 * scale,
                    1.0 * scale,
                    (area.height - 10.0 * scale).max(1.0),
                ),
                COLOR_TEXT,
            );
        }
    }

    fn paint_table(&self, painter: &Painter<'_>, layout: &PlannerLayout) {
        if matches!(self.model.page(), PlannerPage::Home(_)) {
            self.paint_home_table(painter, layout);
            return;
        }
        if matches!(self.model.page(), PlannerPage::Cp(_)) {
            self.paint_cp_table(painter, layout);
            return;
        }
        if matches!(self.model.page(), PlannerPage::Imperial(_)) {
            self.paint_imperial_table(painter, layout);
            return;
        }
        if matches!(self.model.page(), PlannerPage::Market(_)) {
            self.paint_market_table(painter, layout);
            return;
        }
        if matches!(self.model.page(), PlannerPage::Fairy(_)) {
            self.paint_fairy_table(painter, layout);
            return;
        }
        if matches!(self.model.page(), PlannerPage::Gear(_)) {
            self.paint_gear_table(painter, layout);
            return;
        }
        if matches!(self.model.page(), PlannerPage::Workerman(_)) {
            self.paint_workerman_table(painter, layout);
            return;
        }
        let Some(page) = self.model.big_drops() else {
            return;
        };
        let scale = self.render_scale;
        painter.fill(layout.table, COLOR_PANEL);
        painter.fill(layout.table_header, COLOR_PANEL_ALT);
        painter.fill(
            Rect::new(
                layout.table.x,
                layout.table_header.bottom() - 1.0 * scale,
                layout.table.width,
                1.0 * scale,
            ),
            COLOR_LINE,
        );
        let columns = table_columns(layout.table.x, layout.table.width);
        for (label, column, flags) in [
            ("ITEM", columns[0], DT_LEFT),
            ("CATEGORY", columns[1], DT_LEFT),
            ("QTY", columns[2], DT_RIGHT),
            ("VALUE", columns[3], DT_RIGHT),
        ] {
            painter.text(
                label,
                Rect::new(
                    column.0 + 10.0 * scale,
                    layout.table_header.y,
                    (column.1 - 20.0 * scale).max(0.0),
                    layout.table_header.height,
                ),
                COLOR_MUTED,
                painter.fonts.small,
                flags | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS,
            );
        }
        let rows = &page.entries;
        match &page.state {
            PageState::Loading => {
                painter.text(
                    "Reading the local profile…",
                    Rect::new(
                        layout.table.x + 14.0 * scale,
                        layout.table_rows.y,
                        (layout.table.width - 28.0 * scale).max(0.0),
                        layout.table_rows.height,
                    ),
                    COLOR_MUTED,
                    painter.fonts.body,
                    DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS,
                );
                return;
            }
            PageState::Unavailable(message) => {
                painter.text(
                    "Journal unavailable",
                    Rect::new(
                        layout.table.x + 14.0 * scale,
                        layout.table_rows.y + 16.0 * scale,
                        layout.table.width - 28.0 * scale,
                        24.0 * scale,
                    ),
                    COLOR_TEXT,
                    painter.fonts.body,
                    DT_LEFT | DT_SINGLELINE | DT_NOPREFIX,
                );
                painter.text(
                    message,
                    Rect::new(
                        layout.table.x + 14.0 * scale,
                        layout.table_rows.y + 44.0 * scale,
                        layout.table.width - 28.0 * scale,
                        (layout.table_rows.height - 56.0 * scale).max(0.0),
                    ),
                    COLOR_MUTED,
                    painter.fonts.small,
                    DT_LEFT | DT_NOPREFIX | DT_WORDBREAK,
                );
                return;
            }
            PageState::Ready if rows.is_empty() => {
                painter.text(
                    "No qualifying accepted drops yet.",
                    Rect::new(
                        layout.table.x + 14.0 * scale,
                        layout.table_rows.y + 18.0 * scale,
                        layout.table.width - 28.0 * scale,
                        22.0 * scale,
                    ),
                    COLOR_TEXT,
                    painter.fonts.body,
                    DT_LEFT | DT_SINGLELINE | DT_NOPREFIX,
                );
                painter.text(
                    "Only accepted loot enters this journal; a missed read stays unknown.",
                    Rect::new(
                        layout.table.x + 14.0 * scale,
                        layout.table_rows.y + 46.0 * scale,
                        layout.table.width - 28.0 * scale,
                        44.0 * scale,
                    ),
                    COLOR_MUTED,
                    painter.fonts.small,
                    DT_LEFT | DT_NOPREFIX | DT_WORDBREAK,
                );
                return;
            }
            PageState::Ready => {}
        }
        let visible = layout.visible_rows();
        let first = self.model.offset.min(rows.len());
        let count = visible.min(rows.len().saturating_sub(first));
        for slot in 0..count {
            let index = first + slot;
            let row = &rows[index];
            let top = layout.table_rows.y + slot as f32 * layout.row_height;
            let row_rect = Rect::new(
                layout.table_rows.x,
                top,
                layout.table_rows.width,
                layout.row_height,
            );
            if self.model.selected == Some(index) {
                painter.fill(row_rect, COLOR_SELECTED);
                painter.fill(
                    Rect::new(row_rect.x, row_rect.y, 2.0 * scale, row_rect.height),
                    COLOR_ACCENT,
                );
            }
            painter.fill(
                Rect::new(row_rect.x, row_rect.bottom() - 1.0, row_rect.width, 1.0),
                COLOR_LINE,
            );
            let text_top = row_rect.y + (layout.row_height - 18.0 * scale) / 2.0;
            let cells = [
                (row.item.as_str(), columns[0], DT_LEFT, COLOR_TEXT),
                (
                    row.category.as_str(),
                    columns[1],
                    DT_LEFT,
                    category_color(&row.category),
                ),
                (
                    &format_count(Some(row.quantity)),
                    columns[2],
                    DT_RIGHT,
                    COLOR_TEXT,
                ),
                (&format_silver(row.value), columns[3], DT_RIGHT, COLOR_TEXT),
            ];
            for (text, column, flags, color) in cells {
                painter.text(
                    text,
                    Rect::new(
                        column.0 + 10.0 * scale,
                        text_top,
                        (column.1 - 20.0 * scale).max(0.0),
                        18.0 * scale,
                    ),
                    color,
                    painter.fonts.small,
                    flags | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
                );
            }
        }
        if self.has_focus && self.model.focus == FocusArea::Rows {
            painter.frame(layout.table_rows, COLOR_FOCUS);
        }
        if rows.len() > visible {
            let track = Rect::new(
                layout.table.right() - 6.0 * scale,
                layout.table_rows.y + 4.0 * scale,
                3.0 * scale,
                (layout.table_rows.height - 8.0 * scale).max(1.0),
            );
            painter.fill(track, COLOR_LINE);
            let thumb_height = (track.height * visible as f32 / rows.len() as f32)
                .max(24.0 * scale)
                .min(track.height);
            let max_offset = rows.len().saturating_sub(visible).max(1);
            let thumb_y = track.y
                + (track.height - thumb_height) * self.model.offset as f32 / max_offset as f32;
            painter.fill(
                Rect::new(track.x, thumb_y, track.width, thumb_height),
                COLOR_ACCENT,
            );
        }
    }

    fn paint_detail(&self, painter: &Painter<'_>, layout: &PlannerLayout) {
        if matches!(self.model.page(), PlannerPage::Home(_)) {
            self.paint_home_detail(painter, layout);
            return;
        }
        if matches!(self.model.page(), PlannerPage::Cp(_)) {
            self.paint_cp_detail(painter, layout);
            return;
        }
        if matches!(self.model.page(), PlannerPage::Imperial(_)) {
            self.paint_imperial_detail(painter, layout);
            return;
        }
        if matches!(self.model.page(), PlannerPage::Market(_)) {
            self.paint_market_detail(painter, layout);
            return;
        }
        if matches!(self.model.page(), PlannerPage::Fairy(_)) {
            self.paint_fairy_detail(painter, layout);
            return;
        }
        if matches!(self.model.page(), PlannerPage::Gear(_)) {
            self.paint_gear_detail(painter, layout);
            return;
        }
        if matches!(self.model.page(), PlannerPage::Workerman(_)) {
            self.paint_workerman_detail(painter, layout);
            return;
        }
        let scale = self.render_scale;
        painter.fill(layout.detail, COLOR_PANEL);
        painter.fill(
            Rect::new(
                layout.detail.x,
                layout.detail.y,
                3.0 * scale,
                layout.detail.height,
            ),
            COLOR_LINE,
        );
        painter.text(
            "SELECTED DROP",
            Rect::new(
                layout.detail.x + 16.0 * scale,
                layout.detail.y + 14.0 * scale,
                layout.detail.width - 32.0 * scale,
                16.0 * scale,
            ),
            COLOR_MUTED,
            painter.fonts.small,
            DT_LEFT | DT_SINGLELINE | DT_NOPREFIX,
        );
        let Some(page) = self.model.big_drops() else {
            return;
        };
        let Some(row) = self
            .model
            .selected
            .and_then(|index| page.entries.get(index))
        else {
            let hint = match page.state {
                PageState::Loading => "Reading the local profile…",
                PageState::Unavailable(_) => "No journal is available.",
                PageState::Ready => "Select a row to see why it is here.",
            };
            painter.text(
                hint,
                Rect::new(
                    layout.detail.x + 16.0 * scale,
                    layout.detail.y + 42.0 * scale,
                    layout.detail.width - 32.0 * scale,
                    48.0 * scale,
                ),
                COLOR_MUTED,
                painter.fonts.body,
                DT_LEFT | DT_NOPREFIX | DT_WORDBREAK,
            );
            return;
        };
        let x = layout.detail.x + 16.0 * scale;
        let width = layout.detail.width - 32.0 * scale;
        painter.text(
            &row.item,
            Rect::new(x, layout.detail.y + 36.0 * scale, width, 50.0 * scale),
            COLOR_TEXT,
            painter.fonts.body,
            DT_LEFT | DT_NOPREFIX | DT_WORDBREAK,
        );
        painter.text(
            &row.category,
            Rect::new(x, layout.detail.y + 88.0 * scale, width, 18.0 * scale),
            category_color(&row.category),
            painter.fonts.small,
            DT_LEFT | DT_SINGLELINE | DT_NOPREFIX,
        );
        painter.fill(
            Rect::new(x, layout.detail.y + 112.0 * scale, width, 1.0 * scale),
            COLOR_LINE,
        );
        let show_rarity = !page.comparisons.is_empty();
        let rarity_height = if show_rarity { 96.0 * scale } else { 0.0 };
        let rarity_top = layout.detail.bottom() - rarity_height;
        let source_y = if show_rarity {
            rarity_top - 38.0 * scale
        } else {
            layout.detail.bottom() - 46.0 * scale
        };
        let mut y = layout.detail.y + 122.0 * scale;
        let line = if show_rarity {
            18.0 * scale
        } else {
            20.0 * scale
        };
        let mut fields = vec![
            ("Recorded", format_recorded(&row.at)),
            ("Quantity", format_count(Some(row.quantity))),
            ("Value", format_silver(row.value)),
            ("Price basis", row.price_source.clone()),
            ("Time to drop", format_observed(row.observed_seconds)),
            (
                "Lifetime",
                row.lifetime_units
                    .map(|units| format!("{} units", format_count(Some(units))))
                    .unwrap_or_else(|| "Unknown".to_owned()),
            ),
        ];
        if !show_rarity {
            fields.push((
                "Session",
                row.session_id
                    .clone()
                    .unwrap_or_else(|| "Not linked".to_owned()),
            ));
        }
        for (label, value) in fields {
            painter.text(
                label,
                Rect::new(x, y, 88.0 * scale, 18.0 * scale),
                COLOR_MUTED,
                painter.fonts.small,
                DT_LEFT | DT_SINGLELINE | DT_NOPREFIX,
            );
            painter.text(
                &value,
                Rect::new(
                    x + 88.0 * scale,
                    y,
                    (width - 88.0 * scale).max(0.0),
                    18.0 * scale,
                ),
                COLOR_TEXT,
                painter.fonts.small,
                DT_LEFT | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
            );
            y += line;
        }
        let why_y = y + 5.0 * scale;
        let why_text_y = why_y + 18.0 * scale;
        let why_height = (source_y - 6.0 * scale - why_text_y).max(0.0);
        if why_height >= 12.0 * scale {
            painter.text(
                "WHY THIS IS BIG",
                Rect::new(x, why_y, width, 14.0 * scale),
                COLOR_MUTED,
                painter.fonts.small,
                DT_LEFT | DT_SINGLELINE | DT_NOPREFIX,
            );
            painter.text(
                &row.detail,
                Rect::new(x, why_text_y, width, why_height),
                COLOR_TEXT,
                painter.fonts.small,
                DT_LEFT | DT_NOPREFIX | DT_WORDBREAK | DT_END_ELLIPSIS,
            );
        }
        painter.text(
            "SOURCE",
            Rect::new(x, source_y, width, 14.0 * scale),
            COLOR_MUTED,
            painter.fonts.small,
            DT_LEFT | DT_SINGLELINE | DT_NOPREFIX,
        );
        painter.text(
            &row.source,
            Rect::new(x, source_y + 16.0 * scale, width, 16.0 * scale),
            COLOR_MUTED,
            painter.fonts.small,
            DT_LEFT | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
        );
        if show_rarity {
            painter.fill(Rect::new(x, rarity_top, width, 1.0 * scale), COLOR_LINE);
            painter.text(
                "PERSONAL RARITY · H / EVENT",
                Rect::new(x, rarity_top + 6.0 * scale, width, 14.0 * scale),
                COLOR_MUTED,
                painter.fonts.small,
                DT_LEFT | DT_SINGLELINE | DT_NOPREFIX,
            );
            let rows = page.rarity_rows(3);
            if rows.is_empty() {
                painter.text(
                    "No owned trophy or qualified sample yet.",
                    Rect::new(x, rarity_top + 26.0 * scale, width, 30.0 * scale),
                    COLOR_MUTED,
                    painter.fonts.small,
                    DT_LEFT | DT_NOPREFIX | DT_WORDBREAK,
                );
            } else {
                for (index, row) in rows.iter().enumerate() {
                    let line_y = rarity_top + (24.0 + index as f32 * 17.0) * scale;
                    let pace = row
                        .personal_hours_per_event
                        .map(|hours| format!("{hours:.2} h/ev"))
                        .unwrap_or_else(|| {
                            if row.sample_events > 0 {
                                "building sample".to_owned()
                            } else {
                                "no sample".to_owned()
                            }
                        });
                    painter.text(
                        &row.item,
                        Rect::new(x, line_y, (width - 92.0 * scale).max(0.0), 14.0 * scale),
                        COLOR_TEXT,
                        painter.fonts.small,
                        DT_LEFT | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
                    );
                    painter.text(
                        &pace,
                        Rect::new(x + width - 92.0 * scale, line_y, 92.0 * scale, 14.0 * scale),
                        if row.personal_hours_per_event.is_some() {
                            COLOR_TEAL
                        } else {
                            COLOR_MUTED
                        },
                        painter.fonts.small,
                        DT_RIGHT | DT_SINGLELINE | DT_NOPREFIX,
                    );
                }
            }
            painter.text(
                "Measured runs only · no global drop odds.",
                Rect::new(x, rarity_top + 78.0 * scale, width, 14.0 * scale),
                COLOR_MUTED,
                painter.fonts.small,
                DT_LEFT | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
            );
        }
    }

    /// Imported gear builds. The table is a build list; the detail rail shows
    /// the selected build's current and target slots. No row is a profile write.
    fn paint_gear_table(&self, painter: &Painter<'_>, layout: &PlannerLayout) {
        let Some(page) = self.model.gear() else {
            return;
        };
        let scale = self.render_scale;
        painter.fill(layout.table, COLOR_PANEL);
        painter.fill(layout.table_header, COLOR_PANEL_ALT);
        painter.fill(
            Rect::new(
                layout.table.x,
                layout.table_header.bottom() - 1.0 * scale,
                layout.table.width,
                1.0 * scale,
            ),
            COLOR_LINE,
        );
        let columns = table_columns(layout.table.x, layout.table.width);
        for (label, column, flags) in [
            ("BUILD", columns[0], DT_LEFT),
            ("CHARACTER", columns[1], DT_LEFT),
            ("CURRENT", columns[2], DT_RIGHT),
            ("TARGET", columns[3], DT_RIGHT),
        ] {
            painter.text(
                label,
                Rect::new(
                    column.0 + 10.0 * scale,
                    layout.table_header.y,
                    (column.1 - 20.0 * scale).max(0.0),
                    layout.table_header.height,
                ),
                COLOR_MUTED,
                painter.fonts.small,
                flags | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS,
            );
        }
        match &page.state {
            PageState::Loading => {
                painter.text(
                    "Reading imported gear state…",
                    Rect::new(
                        layout.table.x + 14.0 * scale,
                        layout.table_rows.y,
                        (layout.table.width - 28.0 * scale).max(0.0),
                        layout.table_rows.height,
                    ),
                    COLOR_MUTED,
                    painter.fonts.body,
                    DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS,
                );
                return;
            }
            PageState::Unavailable(message) => {
                painter.text(
                    "Gear Studio unavailable",
                    Rect::new(
                        layout.table.x + 14.0 * scale,
                        layout.table_rows.y + 16.0 * scale,
                        layout.table.width - 28.0 * scale,
                        24.0 * scale,
                    ),
                    COLOR_TEXT,
                    painter.fonts.body,
                    DT_LEFT | DT_SINGLELINE | DT_NOPREFIX,
                );
                painter.text(
                    message,
                    Rect::new(
                        layout.table.x + 14.0 * scale,
                        layout.table_rows.y + 44.0 * scale,
                        layout.table.width - 28.0 * scale,
                        (layout.table_rows.height - 56.0 * scale).max(0.0),
                    ),
                    COLOR_MUTED,
                    painter.fonts.small,
                    DT_LEFT | DT_NOPREFIX | DT_WORDBREAK,
                );
                return;
            }
            PageState::Ready if page.builds.is_empty() => {
                painter.text(
                    "No imported builds.",
                    Rect::new(
                        layout.table.x + 14.0 * scale,
                        layout.table_rows.y + 18.0 * scale,
                        layout.table.width - 28.0 * scale,
                        22.0 * scale,
                    ),
                    COLOR_TEXT,
                    painter.fonts.body,
                    DT_LEFT | DT_SINGLELINE | DT_NOPREFIX,
                );
                return;
            }
            PageState::Ready => {}
        }
        let visible = layout.visible_rows();
        let first = self.model.offset.min(page.builds.len());
        let count = visible.min(page.builds.len().saturating_sub(first));
        for slot in 0..count {
            let index = first + slot;
            let build = &page.builds[index];
            let top = layout.table_rows.y + slot as f32 * layout.row_height;
            let row_rect = Rect::new(
                layout.table_rows.x,
                top,
                layout.table_rows.width,
                layout.row_height,
            );
            if self.model.selected == Some(index) {
                painter.fill(row_rect, COLOR_SELECTED);
                painter.fill(
                    Rect::new(row_rect.x, row_rect.y, 2.0 * scale, row_rect.height),
                    COLOR_ACCENT,
                );
            }
            painter.fill(
                Rect::new(row_rect.x, row_rect.bottom() - 1.0, row_rect.width, 1.0),
                COLOR_LINE,
            );
            let text_top = row_rect.y + (layout.row_height - 18.0 * scale) / 2.0;
            let active = page.active.as_deref() == Some(build.id.as_str());
            let name = if active {
                format!("{} · ACTIVE", build.name)
            } else {
                build.name.clone()
            };
            let cells = [
                (name.as_str(), columns[0], DT_LEFT, COLOR_TEXT),
                (
                    if build.character.is_empty() {
                        "—"
                    } else {
                        build.character.as_str()
                    },
                    columns[1],
                    DT_LEFT,
                    COLOR_MUTED,
                ),
                (
                    &format_count(Some(build.current.len() as i64)),
                    columns[2],
                    DT_RIGHT,
                    COLOR_TEXT,
                ),
                (
                    &format_count(Some(build.target.len() as i64)),
                    columns[3],
                    DT_RIGHT,
                    COLOR_TEXT,
                ),
            ];
            for (text, column, flags, color) in cells {
                painter.text(
                    text,
                    Rect::new(
                        column.0 + 10.0 * scale,
                        text_top,
                        (column.1 - 20.0 * scale).max(0.0),
                        18.0 * scale,
                    ),
                    color,
                    painter.fonts.small,
                    flags | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
                );
            }
        }
        if self.has_focus && self.model.focus == FocusArea::Rows {
            painter.frame(layout.table_rows, COLOR_FOCUS);
        }
        if page.builds.len() > visible {
            let track = Rect::new(
                layout.table.right() - 6.0 * scale,
                layout.table_rows.y + 4.0 * scale,
                3.0 * scale,
                (layout.table_rows.height - 8.0 * scale).max(1.0),
            );
            painter.fill(track, COLOR_LINE);
            let thumb_height = (track.height * visible as f32 / page.builds.len() as f32)
                .max(24.0 * scale)
                .min(track.height);
            let max_offset = page.builds.len().saturating_sub(visible).max(1);
            let thumb_y = track.y
                + (track.height - thumb_height) * self.model.offset as f32 / max_offset as f32;
            painter.fill(
                Rect::new(track.x, thumb_y, track.width, thumb_height),
                COLOR_ACCENT,
            );
        }
    }

    fn paint_gear_detail(&self, painter: &Painter<'_>, layout: &PlannerLayout) {
        let Some(page) = self.model.gear() else {
            return;
        };
        let scale = self.render_scale;
        painter.fill(layout.detail, COLOR_PANEL);
        painter.fill(
            Rect::new(
                layout.detail.x,
                layout.detail.y,
                3.0 * scale,
                layout.detail.height,
            ),
            COLOR_LINE,
        );
        painter.text(
            "SELECTED BUILD",
            Rect::new(
                layout.detail.x + 16.0 * scale,
                layout.detail.y + 14.0 * scale,
                layout.detail.width - 32.0 * scale,
                16.0 * scale,
            ),
            COLOR_MUTED,
            painter.fonts.small,
            DT_LEFT | DT_SINGLELINE | DT_NOPREFIX,
        );
        let Some(build) = page.selected_build(self.model.selected) else {
            let hint = match page.state {
                PageState::Loading => "Reading imported gear state…",
                PageState::Unavailable(_) => "No imported gear builds.",
                PageState::Ready => "Select a build to see its slots.",
            };
            painter.text(
                hint,
                Rect::new(
                    layout.detail.x + 16.0 * scale,
                    layout.detail.y + 42.0 * scale,
                    layout.detail.width - 32.0 * scale,
                    48.0 * scale,
                ),
                COLOR_MUTED,
                painter.fonts.body,
                DT_LEFT | DT_NOPREFIX | DT_WORDBREAK,
            );
            return;
        };
        let x = layout.detail.x + 16.0 * scale;
        let width = layout.detail.width - 32.0 * scale;
        painter.text(
            &build.name,
            Rect::new(x, layout.detail.y + 36.0 * scale, width, 24.0 * scale),
            COLOR_TEXT,
            painter.fonts.body,
            DT_LEFT | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
        );
        let active = page.active.as_deref() == Some(build.id.as_str());
        let meta = if build.character.is_empty() {
            if active {
                "ACTIVE · no character label".to_owned()
            } else {
                "No character label".to_owned()
            }
        } else if active {
            format!("ACTIVE · {}", build.character)
        } else {
            build.character.clone()
        };
        painter.text(
            &meta,
            Rect::new(x, layout.detail.y + 62.0 * scale, width, 16.0 * scale),
            if active { COLOR_TEAL } else { COLOR_MUTED },
            painter.fonts.small,
            DT_LEFT | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
        );
        painter.fill(
            Rect::new(x, layout.detail.y + 84.0 * scale, width, 1.0 * scale),
            COLOR_LINE,
        );
        let sheet = format!(
            "AP {}  ·  AAP {}  ·  DP {}",
            format_count(build.ap),
            format_count(build.aap),
            format_count(build.dp)
        );
        painter.text(
            &sheet,
            Rect::new(x, layout.detail.y + 92.0 * scale, width, 16.0 * scale),
            COLOR_TEXT,
            painter.fonts.small,
            DT_LEFT | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
        );
        let budget = build
            .budget
            .map(|value| format!("Budget {} silver", format_silver(Some(value))))
            .unwrap_or_else(|| "Budget unknown".to_owned());
        painter.text(
            &budget,
            Rect::new(x, layout.detail.y + 110.0 * scale, width, 16.0 * scale),
            COLOR_MUTED,
            painter.fonts.small,
            DT_LEFT | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
        );
        painter.fill(
            Rect::new(x, layout.detail.y + 132.0 * scale, width, 1.0 * scale),
            COLOR_LINE,
        );
        let slots = build.slots();
        let line_height = 18.0 * scale;
        let list_top = layout.detail.y + 140.0 * scale;
        let visible = ((layout.detail.bottom() - list_top) / line_height)
            .floor()
            .max(0.0) as usize;
        let max_scroll = slots.len().saturating_sub(visible);
        let scroll = self.gear_detail_scroll.min(max_scroll);
        if slots.is_empty() {
            painter.text(
                "No imported slots for this build.",
                Rect::new(x, list_top, width, 32.0 * scale),
                COLOR_MUTED,
                painter.fonts.small,
                DT_LEFT | DT_NOPREFIX | DT_WORDBREAK,
            );
            return;
        }
        for (offset, (slot, current, target)) in slots.iter().skip(scroll).take(visible).enumerate()
        {
            let y = list_top + offset as f32 * line_height;
            painter.text(
                slot_label(slot),
                Rect::new(x, y, 82.0 * scale, 16.0 * scale),
                COLOR_MUTED,
                painter.fonts.small,
                DT_LEFT | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
            );
            let current = current
                .map(|item| item.label())
                .unwrap_or_else(|| "—".to_owned());
            let target = target
                .map(|item| item.label())
                .unwrap_or_else(|| "—".to_owned());
            painter.text(
                &format!("{current}  →  {target}"),
                Rect::new(
                    x + 82.0 * scale,
                    y,
                    (width - 82.0 * scale).max(0.0),
                    16.0 * scale,
                ),
                if current == target {
                    COLOR_TEXT
                } else {
                    COLOR_TEAL
                },
                painter.fonts.small,
                DT_LEFT | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
            );
        }
        if max_scroll > 0 {
            painter.text(
                &format!("{} / {} slots · wheel to scroll", scroll + 1, slots.len()),
                Rect::new(
                    x,
                    layout.detail.bottom() - 18.0 * scale,
                    width,
                    14.0 * scale,
                ),
                COLOR_MUTED,
                painter.fonts.small,
                DT_LEFT | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
            );
        }
    }

    /// The bundled treasure shelf. It is a catalog, not a collection: every row
    /// comes from the immutable asset, and the detail rail separates catalog
    /// parts from observed loot.
    fn paint_fairy_table(&self, painter: &Painter<'_>, layout: &PlannerLayout) {
        let Some(page) = self.model.fairy() else {
            return;
        };
        let scale = self.render_scale;
        painter.fill(layout.table, COLOR_PANEL);
        painter.fill(layout.table_header, COLOR_PANEL_ALT);
        painter.fill(
            Rect::new(
                layout.table.x,
                layout.table_header.bottom() - 1.0 * scale,
                layout.table.width,
                1.0 * scale,
            ),
            COLOR_LINE,
        );
        let columns = fairy_table_columns(layout.table.x, layout.table.width);
        for (label, column, flags) in [
            ("TREASURE", columns[0], DT_LEFT),
            ("RARITY", columns[1], DT_LEFT),
            ("PARTS", columns[2], DT_RIGHT),
        ] {
            painter.text(
                label,
                Rect::new(
                    column.0 + 8.0 * scale,
                    layout.table_header.y,
                    (column.1 - 16.0 * scale).max(0.0),
                    layout.table_header.height,
                ),
                COLOR_MUTED,
                painter.fonts.small,
                flags | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS,
            );
        }
        match &page.state {
            PageState::Loading => {
                painter.text(
                    "Reading the bundled Fairy catalog…",
                    Rect::new(
                        layout.table.x + 12.0 * scale,
                        layout.table_rows.y + 14.0 * scale,
                        (layout.table.width - 24.0 * scale).max(0.0),
                        22.0 * scale,
                    ),
                    COLOR_MUTED,
                    painter.fonts.body,
                    DT_LEFT | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
                );
                return;
            }
            PageState::Unavailable(message) => {
                painter.text(
                    "Fairy catalog unavailable",
                    Rect::new(
                        layout.table.x + 12.0 * scale,
                        layout.table_rows.y + 14.0 * scale,
                        (layout.table.width - 24.0 * scale).max(0.0),
                        22.0 * scale,
                    ),
                    COLOR_TEXT,
                    painter.fonts.body,
                    DT_LEFT | DT_SINGLELINE | DT_NOPREFIX,
                );
                painter.text(
                    message,
                    Rect::new(
                        layout.table.x + 12.0 * scale,
                        layout.table_rows.y + 42.0 * scale,
                        (layout.table.width - 24.0 * scale).max(0.0),
                        (layout.table_rows.height - 50.0 * scale).max(0.0),
                    ),
                    COLOR_MUTED,
                    painter.fonts.small,
                    DT_LEFT | DT_NOPREFIX | DT_WORDBREAK,
                );
                return;
            }
            PageState::Ready if page.treasures.is_empty() => {
                painter.text(
                    "The bundled Fairy catalog has no treasures.",
                    Rect::new(
                        layout.table.x + 12.0 * scale,
                        layout.table_rows.y + 16.0 * scale,
                        (layout.table.width - 24.0 * scale).max(0.0),
                        22.0 * scale,
                    ),
                    COLOR_TEXT,
                    painter.fonts.body,
                    DT_LEFT | DT_SINGLELINE | DT_NOPREFIX,
                );
                return;
            }
            PageState::Ready => {}
        }
        let visible = layout.visible_rows();
        let first = self.model.offset.min(page.treasures.len());
        let count = visible.min(page.treasures.len().saturating_sub(first));
        let clip = painter.clip(layout.table_rows);
        for slot in 0..count {
            let index = first + slot;
            let row = &page.treasures[index];
            let top = layout.table_rows.y + slot as f32 * layout.row_height;
            let row_rect = Rect::new(
                layout.table_rows.x,
                top,
                layout.table_rows.width,
                layout.row_height,
            );
            if self.model.selected == Some(index) {
                painter.fill(row_rect, COLOR_SELECTED);
                painter.fill(
                    Rect::new(row_rect.x, row_rect.y, 2.0 * scale, row_rect.height),
                    COLOR_ACCENT,
                );
            }
            painter.fill(
                Rect::new(row_rect.x, row_rect.bottom() - 1.0, row_rect.width, 1.0),
                COLOR_LINE,
            );
            let text_top = row_rect.y + (layout.row_height - 17.0 * scale) / 2.0;
            let cells = [
                (row.name.clone(), columns[0], DT_LEFT, COLOR_TEXT),
                (
                    if row.rarity.is_empty() {
                        "—".to_owned()
                    } else {
                        row.rarity.clone()
                    },
                    columns[1],
                    DT_LEFT,
                    if row.rarity.is_empty() {
                        COLOR_MUTED
                    } else {
                        COLOR_TEAL
                    },
                ),
                (
                    format_count(Some(row.parts.len() as i64)),
                    columns[2],
                    DT_RIGHT,
                    COLOR_TEXT,
                ),
            ];
            for (text, column, flags, color) in cells {
                painter.text(
                    &text,
                    Rect::new(
                        column.0 + 8.0 * scale,
                        text_top,
                        (column.1 - 16.0 * scale).max(0.0),
                        17.0 * scale,
                    ),
                    color,
                    painter.fonts.small,
                    flags | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
                );
            }
        }
        painter.restore(clip);
        if self.has_focus && self.model.focus == FocusArea::Rows {
            painter.frame(layout.table_rows, COLOR_FOCUS);
        }
        if page.treasures.len() > visible {
            let track = Rect::new(
                layout.table.right() - 6.0 * scale,
                layout.table_rows.y + 4.0 * scale,
                3.0 * scale,
                (layout.table_rows.height - 8.0 * scale).max(1.0),
            );
            painter.fill(track, COLOR_LINE);
            let thumb_height = (track.height * visible as f32 / page.treasures.len() as f32)
                .max(24.0 * scale)
                .min(track.height);
            let max_offset = page.treasures.len().saturating_sub(visible).max(1);
            let thumb_y = track.y
                + (track.height - thumb_height) * self.model.offset as f32 / max_offset as f32;
            painter.fill(
                Rect::new(track.x, thumb_y, track.width, thumb_height),
                COLOR_ACCENT,
            );
        }
    }

    /// Cached Workerman jobs. The table is read-only; a missing model or price
    /// stays visible as an unknown value.
    fn paint_workerman_table(&self, painter: &Painter<'_>, layout: &PlannerLayout) {
        let Some(page) = self.model.workerman() else {
            return;
        };
        let scale = self.render_scale;
        painter.fill(layout.table, COLOR_PANEL);
        painter.fill(layout.table_header, COLOR_PANEL_ALT);
        painter.fill(
            Rect::new(
                layout.table.x,
                layout.table_header.bottom() - 1.0 * scale,
                layout.table.width,
                1.0 * scale,
            ),
            COLOR_LINE,
        );
        let columns = workerman_table_columns(layout.table.x, layout.table.width);
        for (label, column, flags) in [
            ("JOB", columns[0], DT_LEFT),
            ("TOWN", columns[1], DT_LEFT),
            ("CP", columns[2], DT_RIGHT),
            ("NET / DAY", columns[3], DT_RIGHT),
        ] {
            painter.text(
                label,
                Rect::new(
                    column.0 + 8.0 * scale,
                    layout.table_header.y,
                    (column.1 - 16.0 * scale).max(0.0),
                    layout.table_header.height,
                ),
                COLOR_MUTED,
                painter.fonts.small,
                flags | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS,
            );
        }
        match &page.state {
            PageState::Loading => {
                painter.text(
                    "Reading the cached Workerman reference…",
                    Rect::new(
                        layout.table.x + 12.0 * scale,
                        layout.table_rows.y + 14.0 * scale,
                        (layout.table.width - 24.0 * scale).max(0.0),
                        22.0 * scale,
                    ),
                    COLOR_MUTED,
                    painter.fonts.body,
                    DT_LEFT | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
                );
                return;
            }
            PageState::Unavailable(message) => {
                painter.text(
                    "Workerman cache unavailable",
                    Rect::new(
                        layout.table.x + 12.0 * scale,
                        layout.table_rows.y + 14.0 * scale,
                        (layout.table.width - 24.0 * scale).max(0.0),
                        22.0 * scale,
                    ),
                    COLOR_TEXT,
                    painter.fonts.body,
                    DT_LEFT | DT_SINGLELINE | DT_NOPREFIX,
                );
                painter.text(
                    message,
                    Rect::new(
                        layout.table.x + 12.0 * scale,
                        layout.table_rows.y + 42.0 * scale,
                        (layout.table.width - 24.0 * scale).max(0.0),
                        (layout.table_rows.height - 50.0 * scale).max(0.0),
                    ),
                    COLOR_MUTED,
                    painter.fonts.small,
                    DT_LEFT | DT_NOPREFIX | DT_WORDBREAK,
                );
                return;
            }
            PageState::Ready if page.rows.is_empty() => {
                painter.text(
                    "The cached reference has no supported jobs.",
                    Rect::new(
                        layout.table.x + 12.0 * scale,
                        layout.table_rows.y + 16.0 * scale,
                        (layout.table.width - 24.0 * scale).max(0.0),
                        22.0 * scale,
                    ),
                    COLOR_TEXT,
                    painter.fonts.body,
                    DT_LEFT | DT_SINGLELINE | DT_NOPREFIX,
                );
                return;
            }
            PageState::Ready => {}
        }
        let visible = layout.visible_rows();
        let first = self.model.offset.min(page.rows.len());
        let count = visible.min(page.rows.len().saturating_sub(first));
        let clip = painter.clip(layout.table_rows);
        for slot in 0..count {
            let index = first + slot;
            let row = &page.rows[index];
            let top = layout.table_rows.y + slot as f32 * layout.row_height;
            let row_rect = Rect::new(
                layout.table_rows.x,
                top,
                layout.table_rows.width,
                layout.row_height,
            );
            if self.model.selected == Some(index) {
                painter.fill(row_rect, COLOR_SELECTED);
                painter.fill(
                    Rect::new(row_rect.x, row_rect.y, 2.0 * scale, row_rect.height),
                    COLOR_ACCENT,
                );
            }
            painter.fill(
                Rect::new(row_rect.x, row_rect.bottom() - 1.0, row_rect.width, 1.0),
                COLOR_LINE,
            );
            let text_top = row_rect.y + (layout.row_height - 17.0 * scale) / 2.0;
            let cells = [
                (
                    row.name.clone(),
                    columns[0],
                    DT_LEFT,
                    if row.error.is_some() {
                        COLOR_GOLD
                    } else {
                        COLOR_TEXT
                    },
                ),
                (
                    if row.town.is_empty() {
                        "—".to_owned()
                    } else {
                        row.town.clone()
                    },
                    columns[1],
                    DT_LEFT,
                    COLOR_MUTED,
                ),
                (
                    format_count(row.connection_cp),
                    columns[2],
                    DT_RIGHT,
                    COLOR_TEXT,
                ),
                (
                    format_money(row.effective_per_day),
                    columns[3],
                    DT_RIGHT,
                    if row.effective_per_day.is_some() {
                        COLOR_TEAL
                    } else {
                        COLOR_GOLD
                    },
                ),
            ];
            for (text, column, flags, color) in cells {
                painter.text(
                    &text,
                    Rect::new(
                        column.0 + 8.0 * scale,
                        text_top,
                        (column.1 - 16.0 * scale).max(0.0),
                        17.0 * scale,
                    ),
                    color,
                    painter.fonts.small,
                    flags | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
                );
            }
        }
        painter.restore(clip);
        if self.has_focus && self.model.focus == FocusArea::Rows {
            painter.frame(layout.table_rows, COLOR_FOCUS);
        }
        if page.rows.len() > visible {
            let track = Rect::new(
                layout.table.right() - 6.0 * scale,
                layout.table_rows.y + 4.0 * scale,
                3.0 * scale,
                (layout.table_rows.height - 8.0 * scale).max(1.0),
            );
            painter.fill(track, COLOR_LINE);
            let thumb_height = (track.height * visible as f32 / page.rows.len() as f32)
                .max(24.0 * scale)
                .min(track.height);
            let max_offset = page.rows.len().saturating_sub(visible).max(1);
            let thumb_y = track.y
                + (track.height - thumb_height) * self.model.offset as f32 / max_offset as f32;
            painter.fill(
                Rect::new(track.x, thumb_y, track.width, thumb_height),
                COLOR_ACCENT,
            );
        }
    }

    /// The catalog detail and its scrollable part/find list. The fixed upper
    /// block states what the catalog claims; the body separates source parts
    /// from recorded observations so one can never look like the other.
    fn paint_fairy_detail(&self, painter: &Painter<'_>, layout: &PlannerLayout) {
        let scale = self.render_scale;
        painter.fill(layout.detail, COLOR_PANEL);
        painter.fill(
            Rect::new(
                layout.detail.x,
                layout.detail.y,
                3.0 * scale,
                layout.detail.height,
            ),
            COLOR_LINE,
        );
        painter.text(
            "SELECTED TREASURE",
            Rect::new(
                layout.detail.x + 16.0 * scale,
                layout.detail.y + 13.0 * scale,
                layout.detail.width - 32.0 * scale,
                15.0 * scale,
            ),
            COLOR_MUTED,
            painter.fonts.small,
            DT_LEFT | DT_SINGLELINE | DT_NOPREFIX,
        );
        let Some(page) = self.model.fairy() else {
            return;
        };
        let Some(row) = self
            .model
            .selected
            .and_then(|index| page.treasures.get(index))
        else {
            painter.text(
                match page.state {
                    PageState::Loading => "Reading the bundled Fairy catalog…",
                    PageState::Unavailable(_) => "No Fairy catalog is available.",
                    PageState::Ready => "Select a treasure to inspect its parts.",
                },
                Rect::new(
                    layout.detail.x + 16.0 * scale,
                    layout.detail.y + 40.0 * scale,
                    (layout.detail.width - 32.0 * scale).max(0.0),
                    46.0 * scale,
                ),
                COLOR_MUTED,
                painter.fonts.body,
                DT_LEFT | DT_NOPREFIX | DT_WORDBREAK,
            );
            return;
        };
        let x = layout.detail.x + 16.0 * scale;
        let width = (layout.detail.width - 32.0 * scale).max(0.0);
        painter.text(
            &row.name,
            Rect::new(x, layout.detail.y + 32.0 * scale, width, 38.0 * scale),
            COLOR_TEXT,
            painter.fonts.body,
            DT_LEFT | DT_NOPREFIX | DT_WORDBREAK | DT_END_ELLIPSIS,
        );
        let meta = match (row.rarity.is_empty(), row.tag.is_empty()) {
            (false, false) => format!("{} · {}", row.rarity, row.tag),
            (false, true) => row.rarity.clone(),
            (true, false) => row.tag.clone(),
            (true, true) => "Rarity and source tags unknown".to_owned(),
        };
        painter.text(
            &meta,
            Rect::new(x, layout.detail.y + 72.0 * scale, width, 15.0 * scale),
            COLOR_TEAL,
            painter.fonts.small,
            DT_LEFT | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
        );
        painter.text(
            "BENEFIT",
            Rect::new(x, layout.detail.y + 92.0 * scale, width, 12.0 * scale),
            COLOR_MUTED,
            painter.fonts.small,
            DT_LEFT | DT_SINGLELINE | DT_NOPREFIX,
        );
        painter.text(
            &row.benefit,
            Rect::new(x, layout.detail.y + 106.0 * scale, width, 32.0 * scale),
            COLOR_TEXT,
            painter.fonts.small,
            DT_LEFT | DT_NOPREFIX | DT_WORDBREAK | DT_END_ELLIPSIS,
        );
        painter.text(
            &row.description,
            Rect::new(x, layout.detail.y + 140.0 * scale, width, 44.0 * scale),
            COLOR_MUTED,
            painter.fonts.small,
            DT_LEFT | DT_NOPREFIX | DT_WORDBREAK | DT_END_ELLIPSIS,
        );
        let body_y = layout.detail.y + 190.0 * scale;
        painter.fill(
            Rect::new(x, body_y - 5.0 * scale, width, 1.0 * scale),
            COLOR_LINE,
        );
        let mut rows: Vec<(String, COLORREF)> =
            vec![(format!("PARTS · {}", row.parts.len()), COLOR_MUTED)];
        if row.parts.is_empty() {
            rows.push(("The catalog names no parts.".to_owned(), COLOR_MUTED));
        }
        for part in &row.parts {
            rows.push((format!("• {}", part.name), COLOR_TEXT));
            if !part.place.is_empty() {
                rows.push((format!("   {}", part.place), COLOR_MUTED));
            }
        }
        rows.push((
            "RECORDED TREASURE FINDS · OBSERVATIONS".to_owned(),
            COLOR_MUTED,
        ));
        rows.push((
            "Observations, not verified ownership.".to_owned(),
            COLOR_MUTED,
        ));
        rows.push((
            "Identical text cannot identify a piece.".to_owned(),
            COLOR_MUTED,
        ));
        if page.recorded.is_empty() {
            rows.push((
                page.recorded_note
                    .clone()
                    .unwrap_or_else(|| "No treasure-family finds recorded yet.".to_owned()),
                COLOR_MUTED,
            ));
        }
        for find in &page.recorded {
            rows.push((
                format!("• {} × {}", find.item, format_count(Some(find.quantity))),
                COLOR_TEAL,
            ));
        }
        let line_height = 17.0 * scale;
        let visible = (((layout.detail.bottom() - body_y).max(0.0)) / line_height).floor() as usize;
        let max_scroll = rows.len().saturating_sub(visible.max(1));
        let scroll = self.fairy_detail_scroll.min(max_scroll);
        for (index, (text, color)) in rows.iter().skip(scroll).take(visible).enumerate() {
            painter.text(
                text,
                Rect::new(x, body_y + index as f32 * line_height, width, line_height),
                *color,
                painter.fonts.small,
                DT_LEFT | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
            );
        }
        if max_scroll > 0 && visible > 0 {
            painter.text(
                &format!("SCROLL {}/{} · wheel", scroll + 1, max_scroll + 1),
                Rect::new(
                    x,
                    layout.detail.bottom() - 16.0 * scale,
                    width,
                    13.0 * scale,
                ),
                COLOR_MUTED,
                painter.fonts.small,
                DT_RIGHT | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
            );
        }
    }

    fn paint_market_table(&self, painter: &Painter<'_>, layout: &PlannerLayout) {
        let Some(page) = self.model.market() else {
            return;
        };
        let scale = self.render_scale;
        painter.fill(layout.table, COLOR_PANEL);
        painter.fill(layout.table_header, COLOR_PANEL_ALT);
        painter.fill(
            Rect::new(
                layout.table.x,
                layout.table_header.bottom() - 1.0 * scale,
                layout.table.width,
                1.0 * scale,
            ),
            COLOR_LINE,
        );
        let columns = market_table_columns(layout.table.x, layout.table.width);
        for (label, column, flags) in [
            ("ITEM", columns[0], DT_LEFT),
            ("PRICE", columns[1], DT_RIGHT),
            ("STOCK", columns[2], DT_RIGHT),
            ("VOLUME", columns[3], DT_RIGHT),
            ("UPDATED", columns[4], DT_RIGHT),
        ] {
            painter.text(
                label,
                Rect::new(
                    column.0 + 8.0 * scale,
                    layout.table_header.y,
                    (column.1 - 16.0 * scale).max(0.0),
                    layout.table_header.height,
                ),
                COLOR_MUTED,
                painter.fonts.small,
                flags | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS,
            );
        }
        match &page.state {
            PageState::Loading => {
                painter.text(
                    "Reading the cached market rows…",
                    Rect::new(
                        layout.table.x + 12.0 * scale,
                        layout.table_rows.y + 14.0 * scale,
                        (layout.table.width - 24.0 * scale).max(0.0),
                        22.0 * scale,
                    ),
                    COLOR_MUTED,
                    painter.fonts.body,
                    DT_LEFT | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
                );
                return;
            }
            PageState::Unavailable(message) => {
                painter.text(
                    "Market cache unavailable",
                    Rect::new(
                        layout.table.x + 12.0 * scale,
                        layout.table_rows.y + 14.0 * scale,
                        (layout.table.width - 24.0 * scale).max(0.0),
                        22.0 * scale,
                    ),
                    COLOR_TEXT,
                    painter.fonts.body,
                    DT_LEFT | DT_SINGLELINE | DT_NOPREFIX,
                );
                painter.text(
                    message,
                    Rect::new(
                        layout.table.x + 12.0 * scale,
                        layout.table_rows.y + 42.0 * scale,
                        (layout.table.width - 24.0 * scale).max(0.0),
                        (layout.table_rows.height - 50.0 * scale).max(0.0),
                    ),
                    COLOR_MUTED,
                    painter.fonts.small,
                    DT_LEFT | DT_NOPREFIX | DT_WORDBREAK,
                );
                return;
            }
            PageState::Ready if page.rows.is_empty() => {
                painter.text(
                    &format!(
                        "No cached {} items.",
                        page.region.as_deref().unwrap_or("market")
                    ),
                    Rect::new(
                        layout.table.x + 12.0 * scale,
                        layout.table_rows.y + 16.0 * scale,
                        (layout.table.width - 24.0 * scale).max(0.0),
                        22.0 * scale,
                    ),
                    COLOR_TEXT,
                    painter.fonts.body,
                    DT_LEFT | DT_SINGLELINE | DT_NOPREFIX,
                );
                painter.text(
                    "RELOAD CACHE re-reads SQLite. REFRESH QUOTES asks Arsha for the visible IDs; missing prices stay unknown.",
                    Rect::new(
                        layout.table.x + 12.0 * scale,
                        layout.table_rows.y + 42.0 * scale,
                        (layout.table.width - 24.0 * scale).max(0.0),
                        42.0 * scale,
                    ),
                    COLOR_MUTED,
                    painter.fonts.small,
                    DT_LEFT | DT_NOPREFIX | DT_WORDBREAK,
                );
                return;
            }
            PageState::Ready => {}
        }
        let visible = layout.visible_rows();
        let first = self.model.offset.min(page.rows.len());
        let count = visible.min(page.rows.len().saturating_sub(first));
        for slot in 0..count {
            let index = first + slot;
            let row = &page.rows[index];
            let top = layout.table_rows.y + slot as f32 * layout.row_height;
            let row_rect = Rect::new(
                layout.table_rows.x,
                top,
                layout.table_rows.width,
                layout.row_height,
            );
            if self.model.selected == Some(index) {
                painter.fill(row_rect, COLOR_SELECTED);
                painter.fill(
                    Rect::new(row_rect.x, row_rect.y, 2.0 * scale, row_rect.height),
                    COLOR_ACCENT,
                );
            }
            painter.fill(
                Rect::new(row_rect.x, row_rect.bottom() - 1.0, row_rect.width, 1.0),
                COLOR_LINE,
            );
            let text_top = row_rect.y + (layout.row_height - 17.0 * scale) / 2.0;
            let price = row
                .price
                .map(|price| format_silver(Some(price)))
                .unwrap_or_else(|| "UNKNOWN".to_owned());
            let updated = row
                .updated_at
                .as_deref()
                .map(format_market_time)
                .unwrap_or_else(|| "—".to_owned());
            let cells = [
                (row.name.clone(), columns[0], DT_LEFT, COLOR_TEXT),
                (
                    price,
                    columns[1],
                    DT_RIGHT,
                    if row.is_priced() {
                        COLOR_TEAL
                    } else {
                        COLOR_GOLD
                    },
                ),
                (
                    format_count(row.stock),
                    columns[2],
                    DT_RIGHT,
                    if row.stock.is_some() {
                        COLOR_TEXT
                    } else {
                        COLOR_MUTED
                    },
                ),
                (
                    format_volume(row.daily_volume),
                    columns[3],
                    DT_RIGHT,
                    COLOR_TEXT,
                ),
                (updated, columns[4], DT_RIGHT, COLOR_MUTED),
            ];
            for (text, column, flags, color) in cells {
                painter.text(
                    &text,
                    Rect::new(
                        column.0 + 8.0 * scale,
                        text_top,
                        (column.1 - 16.0 * scale).max(0.0),
                        17.0 * scale,
                    ),
                    color,
                    painter.fonts.small,
                    flags | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
                );
            }
        }
        if self.has_focus && self.model.focus == FocusArea::Rows {
            painter.frame(layout.table_rows, COLOR_FOCUS);
        }
        if page.rows.len() > visible {
            let track = Rect::new(
                layout.table.right() - 6.0 * scale,
                layout.table_rows.y + 4.0 * scale,
                3.0 * scale,
                (layout.table_rows.height - 8.0 * scale).max(1.0),
            );
            painter.fill(track, COLOR_LINE);
            let thumb_height = (track.height * visible as f32 / page.rows.len() as f32)
                .max(24.0 * scale)
                .min(track.height);
            let max_offset = page.rows.len().saturating_sub(visible).max(1);
            let thumb_y = track.y
                + (track.height - thumb_height) * self.model.offset as f32 / max_offset as f32;
            painter.fill(
                Rect::new(track.x, thumb_y, track.width, thumb_height),
                COLOR_ACCENT,
            );
        }
    }

    fn paint_market_detail(&self, painter: &Painter<'_>, layout: &PlannerLayout) {
        let scale = self.render_scale;
        painter.fill(layout.detail, COLOR_PANEL);
        painter.fill(
            Rect::new(
                layout.detail.x,
                layout.detail.y,
                3.0 * scale,
                layout.detail.height,
            ),
            COLOR_LINE,
        );
        painter.text(
            "CACHED ITEM",
            Rect::new(
                layout.detail.x + 16.0 * scale,
                layout.detail.y + 13.0 * scale,
                layout.detail.width - 32.0 * scale,
                15.0 * scale,
            ),
            COLOR_MUTED,
            painter.fonts.small,
            DT_LEFT | DT_SINGLELINE | DT_NOPREFIX,
        );
        let Some(page) = self.model.market() else {
            return;
        };
        let Some(row) = self.model.selected.and_then(|index| page.rows.get(index)) else {
            painter.text(
                match page.state {
                    PageState::Loading => "Reading the cached market rows…",
                    PageState::Unavailable(_) => "No market cache is available.",
                    PageState::Ready => "Select an item to inspect its cached quote.",
                },
                Rect::new(
                    layout.detail.x + 16.0 * scale,
                    layout.detail.y + 40.0 * scale,
                    (layout.detail.width - 32.0 * scale).max(0.0),
                    46.0 * scale,
                ),
                COLOR_MUTED,
                painter.fonts.body,
                DT_LEFT | DT_NOPREFIX | DT_WORDBREAK,
            );
            return;
        };
        let x = layout.detail.x + 16.0 * scale;
        let width = (layout.detail.width - 32.0 * scale).max(0.0);
        painter.text(
            &row.name,
            Rect::new(x, layout.detail.y + 34.0 * scale, width, 42.0 * scale),
            COLOR_TEXT,
            painter.fonts.body,
            DT_LEFT | DT_NOPREFIX | DT_WORDBREAK | DT_END_ELLIPSIS,
        );
        let meta = match (row.id, row.category) {
            (Some(id), Some(category)) => format!("Item #{id} · category {category}"),
            (Some(id), None) => format!("Item #{id}"),
            (None, _) => "No exact cached item ID".to_owned(),
        };
        painter.text(
            &meta,
            Rect::new(x, layout.detail.y + 78.0 * scale, width, 15.0 * scale),
            COLOR_MUTED,
            painter.fonts.small,
            DT_LEFT | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
        );
        painter.fill(
            Rect::new(x, layout.detail.y + 98.0 * scale, width, 1.0 * scale),
            COLOR_LINE,
        );
        let fields = [
            (
                "Price",
                row.price
                    .map(|price| format_silver(Some(price)))
                    .unwrap_or_else(|| "Unknown".to_owned()),
            ),
            (
                "Stock",
                row.stock
                    .map(|stock| format_count(Some(stock)))
                    .unwrap_or_else(|| "Unknown".to_owned()),
            ),
            (
                "Daily volume",
                row.daily_volume
                    .map(|volume| format_volume(Some(volume)))
                    .unwrap_or_else(|| "Unknown".to_owned()),
            ),
            (
                "Updated",
                row.updated_at
                    .as_deref()
                    .map(format_market_detail_time)
                    .unwrap_or_else(|| "Never".to_owned()),
            ),
            ("Basis", row.basis.clone()),
            (
                "Region",
                page.region.clone().unwrap_or_else(|| "Unknown".to_owned()),
            ),
        ];
        let mut y = layout.detail.y + 108.0 * scale;
        for (label, value) in fields {
            painter.text(
                label,
                Rect::new(x, y, 88.0 * scale, 15.0 * scale),
                COLOR_MUTED,
                painter.fonts.small,
                DT_LEFT | DT_SINGLELINE | DT_NOPREFIX,
            );
            painter.text(
                &value,
                Rect::new(
                    x + 88.0 * scale,
                    y,
                    (width - 88.0 * scale).max(0.0),
                    15.0 * scale,
                ),
                if label == "Price" && row.price.is_none() {
                    COLOR_GOLD
                } else {
                    COLOR_TEXT
                },
                painter.fonts.small,
                DT_LEFT | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
            );
            y += 18.0 * scale;
        }
        y += 6.0 * scale;
        painter.fill(Rect::new(x, y, width, 1.0 * scale), COLOR_LINE);
        y += 6.0 * scale;
        painter.text(
            "SOURCE",
            Rect::new(x, y, width, 13.0 * scale),
            COLOR_MUTED,
            painter.fonts.small,
            DT_LEFT | DT_SINGLELINE | DT_NOPREFIX,
        );
        painter.text(
            &row.source,
            Rect::new(x, y + 17.0 * scale, width, 40.0 * scale),
            COLOR_TEXT,
            painter.fonts.small,
            DT_LEFT | DT_NOPREFIX | DT_WORDBREAK | DT_END_ELLIPSIS,
        );
        y += 64.0 * scale;
        painter.text(
            if row.price.is_some() {
                "Cached quote only. This is not a promise that a large stack sells at this price."
            } else {
                "No cached market price for this item. It is not zero; reload after the browser writes a quote."
            },
            Rect::new(
                x,
                y,
                width,
                (layout.detail.bottom() - y).max(0.0),
            ),
            COLOR_MUTED,
            painter.fonts.small,
            DT_LEFT | DT_NOPREFIX | DT_WORDBREAK | DT_END_ELLIPSIS,
        );
    }

    fn paint_imperial_table(&self, painter: &Painter<'_>, layout: &PlannerLayout) {
        let Some(page) = self.model.imperial() else {
            return;
        };
        let scale = self.render_scale;
        painter.fill(layout.table, COLOR_PANEL);
        painter.fill(layout.table_header, COLOR_PANEL_ALT);
        painter.fill(
            Rect::new(
                layout.table.x,
                layout.table_header.bottom() - 1.0 * scale,
                layout.table.width,
                1.0 * scale,
            ),
            COLOR_LINE,
        );
        let columns = imperial_table_columns(layout.table.x, layout.table.width);
        for (index, label) in imperial_table_headers(layout.table.width, scale)
            .into_iter()
            .enumerate()
        {
            let column = columns[index];
            let flags = if index == 0 { DT_LEFT } else { DT_RIGHT };
            let multiline = label.contains('\n');
            painter.text(
                label,
                Rect::new(
                    column.0 + 8.0 * scale,
                    layout.table_header.y + if multiline { 3.0 * scale } else { 0.0 },
                    (column.1 - 16.0 * scale).max(0.0),
                    layout.table_header.height - if multiline { 4.0 * scale } else { 0.0 },
                ),
                COLOR_MUTED,
                painter.fonts.small,
                if multiline {
                    flags | DT_WORDBREAK | DT_NOPREFIX
                } else {
                    flags | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS
                },
            );
        }
        match &page.state {
            PageState::Loading => {
                painter.text(
                    "Reading cached quotes and CP…",
                    Rect::new(
                        layout.table.x + 12.0 * scale,
                        layout.table_rows.y + 14.0 * scale,
                        (layout.table.width - 24.0 * scale).max(0.0),
                        22.0 * scale,
                    ),
                    COLOR_MUTED,
                    painter.fonts.body,
                    DT_LEFT | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
                );
                return;
            }
            PageState::Unavailable(message) => {
                painter.text(
                    "Imperial unavailable",
                    Rect::new(
                        layout.table.x + 12.0 * scale,
                        layout.table_rows.y + 14.0 * scale,
                        (layout.table.width - 24.0 * scale).max(0.0),
                        22.0 * scale,
                    ),
                    COLOR_TEXT,
                    painter.fonts.body,
                    DT_LEFT | DT_SINGLELINE | DT_NOPREFIX,
                );
                painter.text(
                    message,
                    Rect::new(
                        layout.table.x + 12.0 * scale,
                        layout.table_rows.y + 42.0 * scale,
                        (layout.table.width - 24.0 * scale).max(0.0),
                        (layout.table_rows.height - 50.0 * scale).max(0.0),
                    ),
                    COLOR_MUTED,
                    painter.fonts.small,
                    DT_LEFT | DT_NOPREFIX | DT_WORDBREAK,
                );
                return;
            }
            PageState::Ready if page.rows.is_empty() => {
                painter.text(
                    "No fully priced box in this filter.",
                    Rect::new(
                        layout.table.x + 12.0 * scale,
                        layout.table_rows.y + 16.0 * scale,
                        (layout.table.width - 24.0 * scale).max(0.0),
                        22.0 * scale,
                    ),
                    COLOR_TEXT,
                    painter.fonts.body,
                    DT_LEFT | DT_SINGLELINE | DT_NOPREFIX,
                );
                painter.text(
                    "Unknown stock and unknown price stay visible; they never rank as zero.",
                    Rect::new(
                        layout.table.x + 12.0 * scale,
                        layout.table_rows.y + 42.0 * scale,
                        (layout.table.width - 24.0 * scale).max(0.0),
                        42.0 * scale,
                    ),
                    COLOR_MUTED,
                    painter.fonts.small,
                    DT_LEFT | DT_NOPREFIX | DT_WORDBREAK,
                );
                return;
            }
            PageState::Ready => {}
        }
        let visible = layout.visible_rows();
        let first = self.model.offset.min(page.rows.len());
        let count = visible.min(page.rows.len().saturating_sub(first));
        for slot in 0..count {
            let index = first + slot;
            let row = &page.rows[index];
            let base = row.buy.as_ref().or(row.craft.as_ref());
            let Some(base) = base else {
                continue;
            };
            let top = layout.table_rows.y + slot as f32 * layout.row_height;
            let row_rect = Rect::new(
                layout.table_rows.x,
                top,
                layout.table_rows.width,
                layout.row_height,
            );
            if self.model.selected == Some(index) {
                painter.fill(row_rect, COLOR_SELECTED);
                painter.fill(
                    Rect::new(row_rect.x, row_rect.y, 2.0 * scale, row_rect.height),
                    COLOR_ACCENT,
                );
            }
            painter.fill(
                Rect::new(row_rect.x, row_rect.bottom() - 1.0, row_rect.width, 1.0),
                COLOR_LINE,
            );
            let text_top = row_rect.y + (layout.row_height - 17.0 * scale) / 2.0;
            let buy_profit = row.buy.as_ref().and_then(|row| row.profit_per_box());
            let craft_profit = row.craft.as_ref().and_then(|row| row.profit_per_box());
            let stock = imperial_stock_state(row.buy.as_ref());
            let cells = [
                (row.name().to_owned(), columns[0], DT_LEFT, COLOR_TEXT),
                (
                    per_box_quantity(base.quantity, base.boxes),
                    columns[1],
                    DT_RIGHT,
                    COLOR_TEXT,
                ),
                (
                    format_money(Some(base.payout / base.boxes as f64)),
                    columns[2],
                    DT_RIGHT,
                    COLOR_TEXT,
                ),
                (
                    format_profit(buy_profit),
                    columns[3],
                    DT_RIGHT,
                    profit_color(buy_profit),
                ),
                (
                    format_profit(craft_profit),
                    columns[4],
                    DT_RIGHT,
                    profit_color(craft_profit),
                ),
                (stock.0.to_owned(), columns[5], DT_RIGHT, stock.1),
            ];
            for (text, column, flags, color) in cells {
                painter.text(
                    &text,
                    Rect::new(
                        column.0 + 8.0 * scale,
                        text_top,
                        (column.1 - 16.0 * scale).max(0.0),
                        17.0 * scale,
                    ),
                    color,
                    painter.fonts.small,
                    flags | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
                );
            }
        }
        if self.has_focus && self.model.focus == FocusArea::Rows {
            painter.frame(layout.table_rows, COLOR_FOCUS);
        }
        if page.rows.len() > visible {
            let track = Rect::new(
                layout.table.right() - 6.0 * scale,
                layout.table_rows.y + 4.0 * scale,
                3.0 * scale,
                (layout.table_rows.height - 8.0 * scale).max(1.0),
            );
            painter.fill(track, COLOR_LINE);
            let thumb_height = (track.height * visible as f32 / page.rows.len() as f32)
                .max(24.0 * scale)
                .min(track.height);
            let max_offset = page.rows.len().saturating_sub(visible).max(1);
            let thumb_y = track.y
                + (track.height - thumb_height) * self.model.offset as f32 / max_offset as f32;
            painter.fill(
                Rect::new(track.x, thumb_y, track.width, thumb_height),
                COLOR_ACCENT,
            );
        }
    }

    fn paint_imperial_detail(&self, painter: &Painter<'_>, layout: &PlannerLayout) {
        let scale = self.render_scale;
        painter.fill(layout.detail, COLOR_PANEL);
        painter.fill(
            Rect::new(
                layout.detail.x,
                layout.detail.y,
                3.0 * scale,
                layout.detail.height,
            ),
            COLOR_LINE,
        );
        painter.text(
            "SELECTED BOX",
            Rect::new(
                layout.detail.x + 16.0 * scale,
                layout.detail.y + 13.0 * scale,
                layout.detail.width - 32.0 * scale,
                15.0 * scale,
            ),
            COLOR_MUTED,
            painter.fonts.small,
            DT_LEFT | DT_SINGLELINE | DT_NOPREFIX,
        );
        let Some(page) = self.model.imperial() else {
            return;
        };
        let Some(row) = self.model.selected.and_then(|index| page.rows.get(index)) else {
            painter.text(
                match page.state {
                    PageState::Loading => "Reading cached quotes and CP…",
                    PageState::Unavailable(_) => "No Imperial comparison is available.",
                    PageState::Ready => "Select a box to see its whole-run details.",
                },
                Rect::new(
                    layout.detail.x + 16.0 * scale,
                    layout.detail.y + 40.0 * scale,
                    (layout.detail.width - 32.0 * scale).max(0.0),
                    46.0 * scale,
                ),
                COLOR_MUTED,
                painter.fonts.body,
                DT_LEFT | DT_NOPREFIX | DT_WORDBREAK,
            );
            return;
        };
        let x = layout.detail.x + 16.0 * scale;
        let width = (layout.detail.width - 32.0 * scale).max(0.0);
        painter.text(
            row.name(),
            Rect::new(x, layout.detail.y + 34.0 * scale, width, 22.0 * scale),
            COLOR_TEXT,
            painter.fonts.body,
            DT_LEFT | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
        );
        painter.text(
            row.box_name(),
            Rect::new(x, layout.detail.y + 56.0 * scale, width, 15.0 * scale),
            COLOR_MUTED,
            painter.fonts.small,
            DT_LEFT | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
        );
        painter.fill(
            Rect::new(x, layout.detail.y + 76.0 * scale, width, 1.0 * scale),
            COLOR_LINE,
        );
        let base = row.buy.as_ref().or(row.craft.as_ref());
        let buy_stock = imperial_stock_state(row.buy.as_ref());
        let buy_stock_value = row
            .buy
            .as_ref()
            .and_then(|row| row.stock)
            .map(|stock| format_count(Some(stock.round() as i64)))
            .unwrap_or_else(|| "Unknown".to_owned());
        let buy_profit = row.buy.as_ref().and_then(|row| page.potential_total(row));
        let craft_profit = row.craft.as_ref().and_then(|row| page.potential_total(row));
        let mut fields: Vec<(&str, String)> = Vec::new();
        fields.push((
            "Type",
            format!(
                "{} · {} boxes",
                page.kind.label(),
                page.daily_boxes
                    .map(|boxes| format_count(Some(boxes)))
                    .unwrap_or_else(|| "Unknown".to_owned())
            ),
        ));
        fields.push((
            "Buy stock",
            if row.buy.is_some() {
                format!("{buy_stock_value} · {}", buy_stock.0)
            } else {
                "—".to_owned()
            },
        ));
        if let Some(craft) = row.craft.as_ref() {
            let craft_stock = imperial_stock_state(Some(craft));
            fields.push(("Craft stock", craft_stock.0.to_owned()));
        }
        if let Some(base) = base {
            fields.push((
                "Whole run",
                format!(
                    "{} items · {} boxes",
                    format_count(Some(base.quantity)),
                    format_count(Some(base.boxes))
                ),
            ));
            fields.push(("Turn-in", format_money(Some(base.payout))));
        }
        if let Some(buy) = row.buy.as_ref() {
            fields.push((
                "Buy cost",
                format!(
                    "{} total · {} / box",
                    format_money(buy.cost),
                    format_money(buy.cost_per_box())
                ),
            ));
            fields.push(("Buy profit", format_profit(buy.profit)));
        }
        if let Some(craft) = row.craft.as_ref() {
            fields.push((
                "Craft cost",
                format!(
                    "{} total · {} / box",
                    format_money(craft.cost),
                    format_money(craft.cost_per_box())
                ),
            ));
            fields.push(("Craft profit", format_profit(craft.profit)));
            if let Some(runs) = craft.runs {
                fields.push((
                    "Craft actions",
                    format!(
                        "{runs} · surplus {}",
                        craft
                            .surplus
                            .map(|value| format!("{value:.2}"))
                            .unwrap_or_else(|| "Unknown".to_owned())
                    ),
                ));
            }
        }
        fields.push((
            "Potential daily",
            format!(
                "Buy {} · craft {}",
                match buy_profit {
                    Some(_) => format_profit(buy_profit),
                    None => "Unknown".to_owned(),
                },
                match craft_profit {
                    Some(_) => format_profit(craft_profit),
                    None => "Unknown".to_owned(),
                }
            ),
        ));
        fields.push(("Actual", "Not recorded".to_owned()));
        let mut y = layout.detail.y + 86.0 * scale;
        for (label, value) in fields {
            painter.text(
                label,
                Rect::new(x, y, 86.0 * scale, 15.0 * scale),
                COLOR_MUTED,
                painter.fonts.small,
                DT_LEFT | DT_SINGLELINE | DT_NOPREFIX,
            );
            painter.text(
                &value,
                Rect::new(
                    x + 86.0 * scale,
                    y,
                    (width - 86.0 * scale).max(0.0),
                    15.0 * scale,
                ),
                COLOR_TEXT,
                painter.fonts.small,
                DT_LEFT | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
            );
            y += 18.0 * scale;
        }
        y += 4.0 * scale;
        painter.fill(Rect::new(x, y, width, 1.0 * scale), COLOR_LINE);
        y += 6.0 * scale;
        painter.text(
            "CRAFT INPUTS · WHOLE RUN",
            Rect::new(x, y, width, 13.0 * scale),
            COLOR_MUTED,
            painter.fonts.small,
            DT_LEFT | DT_SINGLELINE | DT_NOPREFIX,
        );
        y += 17.0 * scale;
        let ingredients = row
            .craft
            .as_ref()
            .map(|craft| craft.ingredients.as_slice())
            .unwrap_or(&[]);
        if ingredients.is_empty() {
            painter.text(
                "No complete craft route with priced inputs.",
                Rect::new(x, y, width, 30.0 * scale),
                COLOR_MUTED,
                painter.fonts.small,
                DT_LEFT | DT_NOPREFIX | DT_WORDBREAK,
            );
        } else {
            let available = ((layout.detail.bottom() - y) / (32.0 * scale))
                .floor()
                .max(0.0) as usize;
            let shown = available.min(7);
            let start = self
                .imperial_detail_scroll
                .min(ingredients.len().saturating_sub(1));
            for ingredient in ingredients.iter().skip(start).take(shown) {
                painter.text(
                    &ingredient.name,
                    Rect::new(x, y, width, 14.0 * scale),
                    COLOR_TEXT,
                    painter.fonts.small,
                    DT_LEFT | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
                );
                let stock = format_stock_short(ingredient.stock);
                let basis = if ingredient.basis.starts_with("NPC") {
                    "NPC · "
                } else {
                    ""
                };
                painter.text(
                    &format!(
                        "{basis}× {} @ {} · stock {stock}",
                        format_count(Some(ingredient.quantity)),
                        format_money(ingredient.unit),
                    ),
                    Rect::new(x, y + 14.0 * scale, width, 13.0 * scale),
                    if ingredient.unit.is_none() {
                        COLOR_GOLD
                    } else if basis.is_empty() {
                        COLOR_MUTED
                    } else {
                        COLOR_TEAL
                    },
                    painter.fonts.small,
                    DT_LEFT | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
                );
                y += 32.0 * scale;
            }
            if ingredients.len() > start + shown {
                painter.text(
                    &format!(
                        "+ {} more inputs · scroll",
                        ingredients.len() - start - shown
                    ),
                    Rect::new(x, y, width, 14.0 * scale),
                    COLOR_MUTED,
                    painter.fonts.small,
                    DT_LEFT | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
                );
            }
        }
    }

    fn paint_cp_table(&self, painter: &Painter<'_>, layout: &PlannerLayout) {
        let scale = self.render_scale;
        let pad = 6.0 * scale;
        painter.fill(layout.table, COLOR_PANEL);
        painter.fill(layout.table_header, COLOR_PANEL_ALT);
        painter.fill(
            Rect::new(
                layout.table.x,
                layout.table_header.bottom() - 1.0 * scale,
                layout.table.width,
                1.0 * scale,
            ),
            COLOR_LINE,
        );
        let columns = cp_table_columns(layout.table.x, layout.table.width);
        for (label, column, flags) in [
            ("ITEM", columns[0], DT_LEFT),
            ("OWNED", columns[1], DT_RIGHT),
            ("NEED", columns[2], DT_RIGHT),
            ("BUNDLES", columns[3], DT_RIGHT),
            ("SHORT / LEFT", columns[4], DT_RIGHT),
            ("VALUE", columns[5], DT_RIGHT),
        ] {
            painter.text(
                label,
                Rect::new(
                    column.0 + pad,
                    layout.table_header.y,
                    (column.1 - 2.0 * pad).max(0.0),
                    layout.table_header.height,
                ),
                COLOR_MUTED,
                painter.fonts.small,
                flags | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS,
            );
        }
        let Some(page) = self.model.cp() else {
            return;
        };
        match &page.state {
            PageState::Loading => {
                painter.text(
                    "Reading the imported planner state…",
                    Rect::new(
                        layout.table.x + 14.0 * scale,
                        layout.table_rows.y,
                        (layout.table.width - 28.0 * scale).max(0.0),
                        layout.table_rows.height,
                    ),
                    COLOR_MUTED,
                    painter.fonts.body,
                    DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS,
                );
                return;
            }
            PageState::Unavailable(message) => {
                painter.text(
                    "CP plan unavailable",
                    Rect::new(
                        layout.table.x + 14.0 * scale,
                        layout.table_rows.y + 16.0 * scale,
                        layout.table.width - 28.0 * scale,
                        24.0 * scale,
                    ),
                    COLOR_TEXT,
                    painter.fonts.body,
                    DT_LEFT | DT_SINGLELINE | DT_NOPREFIX,
                );
                painter.text(
                    message,
                    Rect::new(
                        layout.table.x + 14.0 * scale,
                        layout.table_rows.y + 44.0 * scale,
                        layout.table.width - 28.0 * scale,
                        (layout.table_rows.height - 56.0 * scale).max(0.0),
                    ),
                    COLOR_MUTED,
                    painter.fonts.small,
                    DT_LEFT | DT_NOPREFIX | DT_WORDBREAK,
                );
                return;
            }
            PageState::Ready if page.counts.is_empty() => {
                painter.text(
                    "No byproduct rows are available.",
                    Rect::new(
                        layout.table.x + 14.0 * scale,
                        layout.table_rows.y + 18.0 * scale,
                        layout.table.width - 28.0 * scale,
                        22.0 * scale,
                    ),
                    COLOR_TEXT,
                    painter.fonts.body,
                    DT_LEFT | DT_SINGLELINE | DT_NOPREFIX,
                );
                painter.text(
                    "The CP catalog did not supply a product for the input form.",
                    Rect::new(
                        layout.table.x + 14.0 * scale,
                        layout.table_rows.y + 46.0 * scale,
                        layout.table.width - 28.0 * scale,
                        44.0 * scale,
                    ),
                    COLOR_MUTED,
                    painter.fonts.small,
                    DT_LEFT | DT_NOPREFIX | DT_WORDBREAK,
                );
                return;
            }
            PageState::Ready => {}
        }
        let rows = &page.counts;
        let visible = layout.visible_rows();
        let first = self.model.offset.min(rows.len());
        let count = visible.min(rows.len().saturating_sub(first));
        for slot in 0..count {
            let index = first + slot;
            let row = &rows[index];
            let top = layout.table_rows.y + slot as f32 * layout.row_height;
            let row_rect = Rect::new(
                layout.table_rows.x,
                top,
                layout.table_rows.width,
                layout.row_height,
            );
            if self.model.selected == Some(index) {
                painter.fill(row_rect, COLOR_SELECTED);
                painter.fill(
                    Rect::new(row_rect.x, row_rect.y, 2.0 * scale, row_rect.height),
                    COLOR_ACCENT,
                );
            }
            painter.fill(
                Rect::new(row_rect.x, row_rect.bottom() - 1.0, row_rect.width, 1.0),
                COLOR_LINE,
            );
            let text_top = row_rect.y + (layout.row_height - 18.0 * scale) / 2.0;
            let owned = format_count(row.quantity);
            let required = page.required_items(row);
            let need = required
                .map(|value| format_count(Some(value)))
                .unwrap_or_else(|| "—".to_owned());
            let bundles = required
                .map(|_| format_count(page.required_batches()))
                .unwrap_or_else(|| "—".to_owned());
            let (short_left, short_color) = match (page.shortage(row), page.leftover(row)) {
                (Some(short), _) if short > 0 => {
                    (format!("-{}", format_count(Some(short))), COLOR_GOLD)
                }
                (_, Some(left)) if left > 0 => {
                    (format!("+{}", format_count(Some(left))), COLOR_TEAL)
                }
                (Some(_), Some(_)) => ("0".to_owned(), COLOR_TEXT),
                _ => ("—".to_owned(), COLOR_MUTED),
            };
            let value = format_money(row.market_value);
            let cells = [
                (row.name.as_str(), columns[0], DT_LEFT, COLOR_TEXT),
                (owned.as_str(), columns[1], DT_RIGHT, COLOR_TEXT),
                (
                    need.as_str(),
                    columns[2],
                    DT_RIGHT,
                    if required.is_some() {
                        COLOR_TEXT
                    } else {
                        COLOR_MUTED
                    },
                ),
                (
                    bundles.as_str(),
                    columns[3],
                    DT_RIGHT,
                    if required.is_some() {
                        COLOR_TEXT
                    } else {
                        COLOR_MUTED
                    },
                ),
                (short_left.as_str(), columns[4], DT_RIGHT, short_color),
                (value.as_str(), columns[5], DT_RIGHT, COLOR_MUTED),
            ];
            for (text, column, flags, color) in cells {
                painter.text(
                    text,
                    Rect::new(
                        column.0 + pad,
                        text_top,
                        (column.1 - 2.0 * pad).max(0.0),
                        18.0 * scale,
                    ),
                    color,
                    painter.fonts.small,
                    flags | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
                );
            }
        }
        if rows.len() > visible {
            let track = Rect::new(
                layout.table.right() - 6.0 * scale,
                layout.table_rows.y + 4.0 * scale,
                3.0 * scale,
                (layout.table_rows.height - 8.0 * scale).max(1.0),
            );
            painter.fill(track, COLOR_LINE);
            let thumb_height = (track.height * visible as f32 / rows.len() as f32)
                .max(24.0 * scale)
                .min(track.height);
            let max_offset = rows.len().saturating_sub(visible).max(1);
            let thumb_y = track.y
                + (track.height - thumb_height) * self.model.offset as f32 / max_offset as f32;
            painter.fill(
                Rect::new(track.x, thumb_y, track.width, thumb_height),
                COLOR_ACCENT,
            );
        }
    }

    fn paint_cp_detail(&self, painter: &Painter<'_>, layout: &PlannerLayout) {
        let scale = self.render_scale;
        painter.fill(layout.detail, COLOR_PANEL);
        painter.fill(
            Rect::new(
                layout.detail.x,
                layout.detail.y,
                3.0 * scale,
                layout.detail.height,
            ),
            COLOR_LINE,
        );
        painter.text(
            "SELECTED COUNT",
            Rect::new(
                layout.detail.x + 16.0 * scale,
                layout.detail.y + 14.0 * scale,
                layout.detail.width - 32.0 * scale,
                16.0 * scale,
            ),
            COLOR_MUTED,
            painter.fonts.small,
            DT_LEFT | DT_SINGLELINE | DT_NOPREFIX,
        );
        let Some(page) = self.model.cp() else {
            return;
        };
        let Some((index, row)) = self
            .model
            .selected
            .and_then(|index| page.counts.get(index).map(|row| (index, row)))
        else {
            let hint = match page.state {
                PageState::Loading => "Reading the imported planner state…",
                PageState::Unavailable(_) => "No CP plan is available.",
                PageState::Ready => "Select a count, or use Tab to edit an input above.",
            };
            painter.text(
                hint,
                Rect::new(
                    layout.detail.x + 16.0 * scale,
                    layout.detail.y + 42.0 * scale,
                    layout.detail.width - 32.0 * scale,
                    48.0 * scale,
                ),
                COLOR_MUTED,
                painter.fonts.body,
                DT_LEFT | DT_NOPREFIX | DT_WORDBREAK,
            );
            return;
        };
        let detail_layout = CpDetailLayout::for_rect(layout.detail, scale);
        painter.text(
            &row.name,
            detail_layout.name,
            COLOR_TEXT,
            painter.fonts.body,
            DT_LEFT | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
        );
        painter.text(
            &format!(
                "OWNED {} · BATCH {} · REMAINDER {}",
                format_count(row.quantity),
                format_count(row.batch),
                format_count(row.leftover)
            ),
            detail_layout.meta,
            COLOR_MUTED,
            painter.fonts.small,
            DT_LEFT | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
        );

        self.paint_cp_route(painter, page, row, index, detail_layout.route);
        self.paint_cp_stock(painter, page, row, index, &detail_layout);
        self.paint_cp_payback(painter, page, detail_layout.payback);
        self.paint_cp_plan(painter, page, detail_layout.plan);
    }

    fn paint_cp_route(
        &self,
        painter: &Painter<'_>,
        page: &CpPage,
        row: &CpCount,
        index: usize,
        area: Rect,
    ) {
        let scale = self.render_scale;
        let body = self.paint_cp_panel(painter, area, "ROUTE · SINGLE PRODUCT");
        match page.route(row) {
            Some(route) => {
                let (route_text, xp_text) = format_route(route);
                painter.text(
                    &route_text,
                    Rect::new(body.x, body.y, body.width, 12.0 * scale),
                    COLOR_TEXT,
                    painter.fonts.small,
                    DT_LEFT | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
                );
                painter.text(
                    &xp_text,
                    Rect::new(body.x, body.y + 12.0 * scale, body.width, 12.0 * scale),
                    COLOR_MUTED,
                    painter.fonts.small,
                    DT_LEFT | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
                );
            }
            None => {
                painter.text(
                    page.route_hint(row, index),
                    body,
                    COLOR_MUTED,
                    painter.fonts.small,
                    DT_LEFT | DT_NOPREFIX | DT_WORDBREAK,
                );
            }
        }
    }

    fn paint_cp_stock(
        &self,
        painter: &Painter<'_>,
        page: &CpPage,
        row: &CpCount,
        index: usize,
        detail: &CpDetailLayout,
    ) {
        let scale = self.render_scale;
        let body = self.paint_cp_panel(painter, detail.stock, "STOCK");
        match page.stock_cover(row) {
            Some(cover) => {
                let pie = detail.pie;
                painter.circle(pie, COLOR_LINE);
                let total = cover.used + cover.shortage + cover.spare;
                if total == 0 {
                    painter.circle(pie, COLOR_TEAL);
                } else {
                    let mut angle = -90.0;
                    for (value, color) in [
                        (cover.used, COLOR_TEAL),
                        (cover.shortage, COLOR_GOLD),
                        (cover.spare, COLOR_MUTED),
                    ] {
                        if value > 0 {
                            let sweep = value as f32 / total as f32 * 360.0;
                            painter.wedge(pie, angle, angle + sweep, color);
                            angle += sweep;
                        }
                    }
                }
                let hole = detail.hole;
                painter.circle(hole, COLOR_PANEL);
                painter.text(
                    &format!("{}%", cover.percent),
                    hole,
                    COLOR_TEXT,
                    painter.fonts.small,
                    DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
                );
                let legend_x = detail.legend.x;
                let legend_width = detail.legend.width;
                for (index, (label, value, color)) in [
                    ("USED", cover.used, COLOR_TEAL),
                    ("SHORT", cover.shortage, COLOR_GOLD),
                    ("SPARE", cover.spare, COLOR_MUTED),
                ]
                .into_iter()
                .enumerate()
                {
                    let legend_y = detail.legend.y + index as f32 * 11.0 * scale;
                    painter.fill(
                        Rect::new(legend_x, legend_y + 4.0 * scale, 7.0 * scale, 7.0 * scale),
                        color,
                    );
                    painter.text(
                        label,
                        Rect::new(
                            legend_x + 12.0 * scale,
                            legend_y,
                            48.0 * scale,
                            11.0 * scale,
                        ),
                        COLOR_MUTED,
                        painter.fonts.small,
                        DT_LEFT | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
                    );
                    painter.text(
                        &format_count(Some(value)),
                        Rect::new(
                            legend_x + 60.0 * scale,
                            legend_y,
                            (legend_width - 60.0 * scale).max(0.0),
                            11.0 * scale,
                        ),
                        COLOR_TEXT,
                        painter.fonts.small,
                        DT_RIGHT | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
                    );
                }
            }
            None => {
                painter.text(
                    page.stock_cover_hint(row, index),
                    body,
                    COLOR_MUTED,
                    painter.fonts.small,
                    DT_LEFT | DT_NOPREFIX | DT_WORDBREAK,
                );
            }
        }
    }

    fn paint_cp_payback(&self, painter: &Painter<'_>, page: &CpPage, area: Rect) {
        let scale = self.render_scale;
        let body = self.paint_cp_panel(painter, area, "PAYBACK · TARGET MIX");
        let payback = page.payback();
        let (cash_text, break_even_text) = format_payback(payback);
        let cash_known = payback.is_some_and(|payback| payback.cash_value.is_some());
        let break_even_known = payback.is_some_and(|payback| payback.break_even_days.is_some());
        for (index, (label, value, color)) in [
            (
                "Cash value",
                cash_text,
                if cash_known { COLOR_TEXT } else { COLOR_MUTED },
            ),
            (
                "Break-even",
                break_even_text,
                if break_even_known {
                    COLOR_TEXT
                } else {
                    COLOR_MUTED
                },
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let y = body.y + index as f32 * 12.0 * scale;
            painter.text(
                label,
                Rect::new(body.x, y, 68.0 * scale, 12.0 * scale),
                COLOR_MUTED,
                painter.fonts.small,
                DT_LEFT | DT_SINGLELINE | DT_NOPREFIX,
            );
            painter.text(
                &value,
                Rect::new(
                    body.x + 68.0 * scale,
                    y,
                    (body.width - 68.0 * scale).max(0.0),
                    12.0 * scale,
                ),
                color,
                painter.fonts.small,
                DT_LEFT | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
            );
        }
    }

    /// Draw the owned mixed plan in the compact fourth panel. The two lines are
    /// a summary; unknown stock or price is named instead of hidden.
    fn paint_cp_plan(&self, painter: &Painter<'_>, page: &CpPage, area: Rect) {
        let scale = self.render_scale;
        painter.fill(area, COLOR_PANEL_ALT);
        painter.frame(area, COLOR_LINE);
        let plan = page.mixed_plan();
        let title = match plan.as_ref() {
            None => "MIXED PLAN",
            Some(plan) if plan.required_batches == 0 => "MIXED PLAN · TARGET REACHED",
            Some(plan) if !plan.counts_complete => "MIXED PLAN · UNKNOWN STOCK",
            Some(plan) if plan.economic_order => "MIXED PLAN · LOWEST CASH",
            Some(_) => "MIXED PLAN · CATALOG ORDER",
        };
        painter.text(
            title,
            Rect::new(
                area.x + 10.0 * scale,
                area.y + 2.0 * scale,
                area.width - 20.0 * scale,
                10.0 * scale,
            ),
            COLOR_TEAL,
            painter.fonts.small,
            DT_LEFT | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
        );
        match plan {
            Some(plan) => {
                let (line, order) = format_mixed_plan(Some(&plan));
                painter.text(
                    &line,
                    Rect::new(
                        area.x + 10.0 * scale,
                        area.y + 13.0 * scale,
                        area.width - 20.0 * scale,
                        10.0 * scale,
                    ),
                    COLOR_TEXT,
                    painter.fonts.small,
                    DT_LEFT | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
                );
                painter.text(
                    &order,
                    Rect::new(
                        area.x + 10.0 * scale,
                        area.y + 23.0 * scale,
                        area.width - 20.0 * scale,
                        10.0 * scale,
                    ),
                    COLOR_MUTED,
                    painter.fonts.small,
                    DT_LEFT | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
                );
            }
            None => painter.text(
                page.mixed_hint(),
                Rect::new(
                    area.x + 10.0 * scale,
                    area.y + 13.0 * scale,
                    area.width - 20.0 * scale,
                    18.0 * scale,
                ),
                COLOR_MUTED,
                painter.fonts.small,
                DT_LEFT | DT_NOPREFIX | DT_WORDBREAK,
            ),
        }
    }

    /// Draw one CP detail panel and return its text body. The three panels use
    /// the same border and title rhythm, so their content stays aligned.
    fn paint_cp_panel(&self, painter: &Painter<'_>, area: Rect, title: &str) -> Rect {
        let scale = self.render_scale;
        painter.fill(area, COLOR_PANEL_ALT);
        painter.frame(area, COLOR_LINE);
        painter.text(
            title,
            Rect::new(
                area.x + 10.0 * scale,
                area.y + 3.0 * scale,
                area.width - 20.0 * scale,
                12.0 * scale,
            ),
            COLOR_TEAL,
            painter.fonts.small,
            DT_LEFT | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
        );
        Rect::new(
            area.x + 10.0 * scale,
            area.y + 17.0 * scale,
            area.width - 20.0 * scale,
            (area.height - 20.0 * scale).max(0.0),
        )
    }

    /// The selected Workerman job. Every line is derived from the cached model;
    /// a missing value is shown as an unknown, never as a zero.
    fn paint_workerman_detail(&self, painter: &Painter<'_>, layout: &PlannerLayout) {
        let scale = self.render_scale;
        painter.fill(layout.detail, COLOR_PANEL);
        painter.fill(
            Rect::new(
                layout.detail.x,
                layout.detail.y,
                3.0 * scale,
                layout.detail.height,
            ),
            COLOR_LINE,
        );
        painter.text(
            "SELECTED JOB",
            Rect::new(
                layout.detail.x + 16.0 * scale,
                layout.detail.y + 14.0 * scale,
                layout.detail.width - 32.0 * scale,
                16.0 * scale,
            ),
            COLOR_MUTED,
            painter.fonts.small,
            DT_LEFT | DT_SINGLELINE | DT_NOPREFIX,
        );
        let Some(page) = self.model.workerman() else {
            return;
        };
        let Some(row) = page.selected_row(self.model.selected) else {
            let hint = match page.state {
                PageState::Loading => "Reading the cached Workerman reference…",
                PageState::Unavailable(_) => "No Workerman cache is available.",
                PageState::Ready => "Select a job to see its modeled values.",
            };
            painter.text(
                hint,
                Rect::new(
                    layout.detail.x + 16.0 * scale,
                    layout.detail.y + 42.0 * scale,
                    layout.detail.width - 32.0 * scale,
                    48.0 * scale,
                ),
                COLOR_MUTED,
                painter.fonts.body,
                DT_LEFT | DT_NOPREFIX | DT_WORDBREAK,
            );
            return;
        };
        let x = layout.detail.x + 16.0 * scale;
        let width = (layout.detail.width - 32.0 * scale).max(0.0);
        painter.text(
            &row.name,
            Rect::new(x, layout.detail.y + 36.0 * scale, width, 20.0 * scale),
            COLOR_TEXT,
            painter.fonts.body,
            DT_LEFT | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
        );
        painter.text(
            &if row.town.is_empty() {
                "Town unknown".to_owned()
            } else {
                row.town.clone()
            },
            Rect::new(x, layout.detail.y + 58.0 * scale, width, 14.0 * scale),
            COLOR_MUTED,
            painter.fonts.small,
            DT_LEFT | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
        );
        let mut lines: Vec<(String, COLORREF)> = vec![
            (
                format!("CONNECTION CP · {}", format_count(row.connection_cp)),
                COLOR_MUTED,
            ),
            (
                format!(
                    "DISTANCE · {}   WORKLOAD · {}",
                    row.distance
                        .map(|value| format!("{value:.0}"))
                        .unwrap_or_else(|| "—".to_owned()),
                    row.workload
                        .map(|value| format!("{value:.0}"))
                        .unwrap_or_else(|| "—".to_owned())
                ),
                COLOR_MUTED,
            ),
            (
                format!(
                    "CYCLE · {}   CYCLES/DAY · {}",
                    row.cycle_minutes
                        .map(|value| format!("{value:.1} min"))
                        .unwrap_or_else(|| "—".to_owned()),
                    row.cycles_per_day
                        .map(|value| format!("{value:.1}"))
                        .unwrap_or_else(|| "—".to_owned())
                ),
                COLOR_MUTED,
            ),
            (
                format!("GROSS / DAY · {}", format_money(row.gross_per_day)),
                COLOR_TEXT,
            ),
            (
                format!("NET / DAY · {}", format_money(row.net_per_day)),
                COLOR_TEXT,
            ),
            (
                format!("EFFECTIVE / DAY · {}", format_money(row.effective_per_day)),
                if row.effective_per_day.is_some() {
                    COLOR_TEAL
                } else {
                    COLOR_GOLD
                },
            ),
            (
                format!(
                    "REQUIRED CP · {}   MIN TARGET · {}",
                    format_count(row.required_cp),
                    format_count(row.minimum_target)
                ),
                COLOR_MUTED,
            ),
            (
                format!(
                    "INVESTMENT · {}   PAYBACK · {}",
                    format_money(row.investment),
                    row.break_even_days
                        .map(|days| format!("{days:.1} days"))
                        .unwrap_or_else(|| "—".to_owned())
                ),
                COLOR_MUTED,
            ),
            (
                if row.eligible {
                    "WHOLE JOB ELIGIBLE".to_owned()
                } else {
                    "WHOLE JOB NOT ELIGIBLE".to_owned()
                },
                if row.eligible { COLOR_TEAL } else { COLOR_GOLD },
            ),
            ("OUTPUTS · MODELED".to_owned(), COLOR_MUTED),
        ];
        if row.outputs.is_empty() {
            lines.push(("No modeled outputs.".to_owned(), COLOR_MUTED));
        }
        for output in &row.outputs {
            lines.push((
                format!(
                    "• {} · {}/day · {}",
                    output.name,
                    format_volume(output.per_day),
                    format_money(output.gross)
                ),
                if output.gross.is_some() {
                    COLOR_TEXT
                } else {
                    COLOR_GOLD
                },
            ));
        }
        if let Some(error) = &row.error {
            lines.push((format!("MODEL · {error}"), COLOR_GOLD));
        } else if !row.status.is_empty() {
            lines.push((row.status.clone(), COLOR_MUTED));
        }
        if let Some(note) = &page.note {
            lines.push((note.clone(), COLOR_MUTED));
        }
        let body_y = layout.detail.y + 84.0 * scale;
        painter.fill(
            Rect::new(x, body_y - 5.0 * scale, width, 1.0 * scale),
            COLOR_LINE,
        );
        let line_height = 17.0 * scale;
        let mut visible =
            (((layout.detail.bottom() - body_y).max(0.0)) / line_height).floor() as usize;
        let overflows = lines.len() > visible;
        if overflows {
            visible = visible.saturating_sub(1);
        }
        let max_scroll = lines.len().saturating_sub(visible);
        let scroll = self.workerman_detail_scroll.min(max_scroll);
        for (index, (text, color)) in lines.iter().skip(scroll).take(visible).enumerate() {
            painter.text(
                text,
                Rect::new(x, body_y + index as f32 * line_height, width, line_height),
                *color,
                painter.fonts.small,
                DT_LEFT | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
            );
        }
        if overflows && visible > 0 {
            painter.text(
                &format!("{} / {} lines · wheel to scroll", scroll + 1, lines.len()),
                Rect::new(
                    x,
                    layout.detail.bottom() - 18.0 * scale,
                    width,
                    14.0 * scale,
                ),
                COLOR_MUTED,
                painter.fonts.small,
                DT_LEFT | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
            );
        }
    }

    fn paint_footer(&self, painter: &Painter<'_>, layout: &PlannerLayout) {
        let scale = self.render_scale;
        painter.fill(
            Rect::new(
                layout.footer.x,
                layout.footer.y,
                layout.footer.width,
                1.0 * scale,
            ),
            COLOR_LINE,
        );
        let left = match self.model.page() {
            PlannerPage::Home(page) => home::footer_text(page),
            PlannerPage::BigDrops(page) => match &page.state {
                PageState::Loading => "Reading the local profile…".to_owned(),
                PageState::Unavailable(_) => "Journal unavailable — F5 retries".to_owned(),
                PageState::Ready => page.basis.clone(),
            },
            PlannerPage::Cp(page) => match &page.state {
                PageState::Loading => "Reading the imported planner state…".to_owned(),
                PageState::Unavailable(_) => "CP plan unavailable — F5 retries".to_owned(),
                PageState::Ready if page.is_edited() => "Edited here — not saved.".to_owned(),
                PageState::Ready => page.basis.clone(),
            },
            PlannerPage::Imperial(page) => match &page.state {
                PageState::Loading => "Reading cached quotes and CP…".to_owned(),
                PageState::Unavailable(_) => "Imperial unavailable — F5 retries".to_owned(),
                PageState::Ready => page.basis.clone(),
            },
            PlannerPage::Market(page) => match &page.state {
                PageState::Loading => "Reading the cached market rows…".to_owned(),
                PageState::Unavailable(_) => "Market cache unavailable — F5 retries".to_owned(),
                PageState::Ready => page.live_note.clone().unwrap_or_else(|| page.basis.clone()),
            },
            PlannerPage::Fairy(page) => match &page.state {
                PageState::Loading => "Reading the bundled Fairy catalog…".to_owned(),
                PageState::Unavailable(_) => "Fairy catalog unavailable — F5 retries".to_owned(),
                PageState::Ready => page
                    .recorded_note
                    .clone()
                    .unwrap_or_else(|| page.basis.clone()),
            },
            PlannerPage::Gear(page) => match &page.state {
                PageState::Loading => "Reading imported gear state…".to_owned(),
                PageState::Unavailable(_) => "Gear Studio unavailable — F5 retries".to_owned(),
                PageState::Ready => page.basis.clone(),
            },
            PlannerPage::Workerman(page) => match &page.state {
                PageState::Loading => "Reading the cached Workerman reference…".to_owned(),
                PageState::Unavailable(_) => "Workerman cache unavailable — F5 retries".to_owned(),
                PageState::Ready => page.note.clone().unwrap_or_else(|| page.basis.clone()),
            },
        };
        painter.text(
            &left,
            Rect::new(
                layout.footer.x,
                layout.footer.y + 6.0 * scale,
                (layout.footer.width * 0.6).max(0.0),
                18.0 * scale,
            ),
            COLOR_MUTED,
            painter.fonts.small,
            DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS,
        );
        let hint = match self.model.focus {
            FocusArea::Navigation => "F5 refresh  ·  ↑↓ switch  ·  Tab focus  ·  Esc close",
            FocusArea::CpInput(_) => "0–9 type  ·  ←→ caret  ·  Enter apply  ·  Esc cancel",
            FocusArea::ImperialMastery => "0–9 type  ·  ←→ caret  ·  Enter apply  ·  Esc cancel",
            FocusArea::Rows if self.model.section == PlannerSection::Imperial => {
                "C/G filters  ·  S sort  ·  ↑↓ select  ·  Tab mastery"
            }
            FocusArea::Rows if self.model.section == PlannerSection::Market => {
                "N/E region  ·  R cache  ·  L live  ·  ↑↓ select"
            }
            FocusArea::Rows if self.model.section == PlannerSection::Home => {
                "↑↓ select  ·  wheel detail  ·  F5 refresh  ·  Esc close"
            }
            FocusArea::Rows if self.model.section == PlannerSection::Fairy => {
                "↑↓ select  ·  wheel detail  ·  F5 refresh  ·  Esc close"
            }
            FocusArea::Rows if self.model.section == PlannerSection::Gear => {
                "↑↓ select  ·  wheel slots  ·  F5 refresh  ·  Esc close"
            }
            FocusArea::Rows if self.model.section == PlannerSection::Workerman => {
                "↑↓ select  ·  F5 refresh  ·  Esc close"
            }
            FocusArea::Rows => "F5 refresh  ·  ↑↓ select  ·  Tab focus  ·  Esc close",
        };
        painter.text(
            hint,
            Rect::new(
                layout.footer.x + layout.footer.width * 0.6,
                layout.footer.y + 6.0 * scale,
                layout.footer.width * 0.4,
                18.0 * scale,
            ),
            COLOR_MUTED,
            painter.fonts.small,
            DT_RIGHT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS,
        );
    }

    fn handle(
        &mut self,
        hwnd: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> Option<LRESULT> {
        if hwnd != self.window {
            return None;
        }
        match message {
            WM_PAINT => {
                self.paint();
                Some(LRESULT(0))
            }
            WM_ERASEBKGND => Some(LRESULT(1)),
            WM_TIMER => {
                if self.poll_refresh() | self.poll_live_refresh() {
                    unsafe {
                        let _ = InvalidateRect(Some(self.window), None, false);
                    }
                }
                if self
                    .run_for
                    .is_some_and(|limit| self.started_at.elapsed() >= limit)
                {
                    self.running.store(false, Ordering::SeqCst);
                }
                Some(LRESULT(0))
            }
            WM_SIZE => {
                self.home_detail_scroll = 0;
                self.imperial_detail_scroll = 0;
                self.fairy_detail_scroll = 0;
                self.gear_detail_scroll = 0;
                self.workerman_detail_scroll = 0;
                let _ = self.refit(false);
                unsafe {
                    let _ = InvalidateRect(Some(self.window), None, false);
                }
                Some(LRESULT(0))
            }
            WM_SETFOCUS => {
                self.has_focus = true;
                unsafe {
                    let _ = InvalidateRect(Some(self.window), None, false);
                }
                Some(LRESULT(0))
            }
            WM_KILLFOCUS => {
                self.has_focus = false;
                unsafe {
                    let _ = InvalidateRect(Some(self.window), None, false);
                }
                Some(LRESULT(0))
            }
            WM_LBUTTONDOWN => {
                let x = (lparam.0 & 0xffff) as u16 as i16 as f32;
                let y = ((lparam.0 >> 16) & 0xffff) as u16 as i16 as f32;
                let layout = self.layout();
                // A click anywhere applies the draft first. An invalid draft is
                // dropped, so a lost focus never leaves a hidden edit behind.
                let committed = self.model.commit_cp_edit();
                let mut trace = committed == Some(true);
                let mut on_input = false;
                let mut filters_changed = false;
                if let Some(form) = layout.cp_form.as_ref() {
                    if let Some(field) = form.field_at(x, y) {
                        self.model.focus_cp_input(field);
                        on_input = true;
                    } else if let Some(target) = form.preset_at(x, y) {
                        if self.model.select_cp_target(target) {
                            trace = true;
                        }
                        on_input = true;
                    }
                }
                if !on_input && self.model.section == PlannerSection::Market {
                    let controls = layout.market_controls;
                    let region = if controls.na.contains(x, y) {
                        Some("NA")
                    } else if controls.eu.contains(x, y) {
                        Some("EU")
                    } else {
                        None
                    };
                    if let Some(region) = region {
                        self.switch_market_region(region);
                        on_input = true;
                        self.model.focus = FocusArea::Rows;
                    } else if controls.reload.contains(x, y) {
                        self.start_refresh(true);
                        on_input = true;
                        self.model.focus = FocusArea::Rows;
                    } else if controls.live.contains(x, y) {
                        self.start_live_refresh();
                        on_input = true;
                        self.model.focus = FocusArea::Rows;
                    }
                }
                if !on_input && self.model.section == PlannerSection::Imperial {
                    let controls = layout.imperial_controls;
                    if controls.cooking.contains(x, y) {
                        if self.with_imperial_page(|page| page.set_kind(ImperialKind::Cooking)) {
                            trace = true;
                        }
                        on_input = true;
                        filters_changed = true;
                    } else if controls.alchemy.contains(x, y) {
                        if self.with_imperial_page(|page| page.set_kind(ImperialKind::Alchemy)) {
                            trace = true;
                        }
                        on_input = true;
                        filters_changed = true;
                    } else if controls.guru.contains(x, y) {
                        if self.with_imperial_page(ImperialPage::toggle_guru) {
                            trace = true;
                        }
                        on_input = true;
                        filters_changed = true;
                    } else if controls.sort.contains(x, y) {
                        if self.with_imperial_page(ImperialPage::toggle_sort) {
                            trace = true;
                        }
                        on_input = true;
                        filters_changed = true;
                    } else if controls.mastery.contains(x, y) {
                        self.model.focus_imperial_mastery();
                        on_input = true;
                    }
                    if on_input {
                        self.model.clamp_selection();
                    }
                    if filters_changed {
                        self.home_detail_scroll = 0;
                        self.imperial_detail_scroll = 0;
                        self.fairy_detail_scroll = 0;
                        self.gear_detail_scroll = 0;
                        self.workerman_detail_scroll = 0;
                        self.model.remember_imperial_filters();
                        self.model.focus = FocusArea::Rows;
                    }
                }
                let mut on_nav = false;
                if !on_input {
                    for section in PlannerSection::ALL {
                        if layout.nav_item(section).contains(x, y) {
                            self.switch_section(section);
                            self.model.focus = FocusArea::Navigation;
                            on_nav = true;
                            break;
                        }
                    }
                }
                if !on_input && !on_nav {
                    if let Some(index) =
                        layout.row_at(x, y, self.model.offset, self.model.row_count())
                    {
                        self.home_detail_scroll = 0;
                        self.imperial_detail_scroll = 0;
                        self.fairy_detail_scroll = 0;
                        self.gear_detail_scroll = 0;
                        self.workerman_detail_scroll = 0;
                        self.model.select(index);
                        self.model.focus = FocusArea::Rows;
                        self.model.ensure_visible(layout.visible_rows());
                    } else if layout.table.contains(x, y) {
                        self.model.focus = FocusArea::Rows;
                    }
                }
                if trace {
                    self.trace_page(self.model.page());
                }
                unsafe {
                    let _ = SetFocus(Some(self.window));
                    let _ = InvalidateRect(Some(self.window), None, false);
                }
                Some(LRESULT(0))
            }
            WM_CHAR => {
                // Digits are handled from WM_KEYDOWN so their virtual keys work
                // for real typing and for the smoke test. Consume the character
                // echo to avoid a default beep or a second insertion.
                if matches!(
                    self.model.focus,
                    FocusArea::CpInput(_) | FocusArea::ImperialMastery
                ) {
                    Some(LRESULT(0))
                } else {
                    None
                }
            }
            WM_MOUSEWHEEL => {
                let delta = ((wparam.0 >> 16) & 0xffff) as u16 as i16;
                if delta != 0 {
                    self.wheel_remainder = self.wheel_remainder.saturating_add(delta);
                    let steps = self.wheel_remainder / 120;
                    if steps != 0 {
                        self.wheel_remainder -= steps * 120;
                        let layout = self.layout();
                        let mut point = POINT {
                            x: (lparam.0 & 0xffff) as u16 as i16 as i32,
                            y: ((lparam.0 >> 16) & 0xffff) as u16 as i16 as i32,
                        };
                        unsafe {
                            let _ = ScreenToClient(self.window, &mut point);
                        }
                        let home_scrolled =
                            self.wheel_home_detail(&layout, point.x as f32, point.y as f32, steps);
                        if !home_scrolled
                            && matches!(self.model.page(), PlannerPage::Imperial(_))
                            && layout.detail.contains(point.x as f32, point.y as f32)
                        {
                            let max = self.imperial_detail_max_scroll(&layout);
                            self.imperial_detail_scroll =
                                detail_scroll_offset(self.imperial_detail_scroll, steps, max);
                        } else if matches!(self.model.page(), PlannerPage::Fairy(_))
                            && layout.detail.contains(point.x as f32, point.y as f32)
                        {
                            self.fairy_detail_scroll =
                                detail_scroll_offset(self.fairy_detail_scroll, steps, 128);
                        } else if matches!(self.model.page(), PlannerPage::Gear(_))
                            && layout.detail.contains(point.x as f32, point.y as f32)
                        {
                            self.gear_detail_scroll =
                                detail_scroll_offset(self.gear_detail_scroll, steps, 22);
                        } else if matches!(self.model.page(), PlannerPage::Workerman(_))
                            && layout.detail.contains(point.x as f32, point.y as f32)
                        {
                            let max = self.workerman_detail_max_scroll(&layout);
                            self.workerman_detail_scroll =
                                detail_scroll_offset(self.workerman_detail_scroll, steps, max);
                        } else {
                            self.model
                                .scroll_by(-(steps as isize) * 3, layout.visible_rows());
                        }
                        unsafe {
                            let _ = InvalidateRect(Some(self.window), None, false);
                        }
                    }
                }
                Some(LRESULT(0))
            }
            WM_KEYDOWN => {
                let key = wparam.0 as u16;
                self.home_detail_scroll = 0;
                self.imperial_detail_scroll = 0;
                self.fairy_detail_scroll = 0;
                self.gear_detail_scroll = 0;
                self.workerman_detail_scroll = 0;
                if self.model.focus == FocusArea::ImperialMastery {
                    let digit = digit_value(key);
                    let mut trace = false;
                    let mut reload = false;
                    let changed = match key {
                        _ if digit.is_some() => {
                            if let Some(digit) = digit {
                                self.with_imperial_page(|page| page.type_digit(digit));
                            }
                            true
                        }
                        k if k == VK_BACK.0 => {
                            self.with_imperial_page(ImperialPage::backspace);
                            true
                        }
                        k if k == VK_DELETE.0 => {
                            self.with_imperial_page(ImperialPage::delete);
                            true
                        }
                        k if k == VK_LEFT.0 => {
                            self.with_imperial_page(|page| page.move_caret(-1));
                            true
                        }
                        k if k == VK_RIGHT.0 => {
                            self.with_imperial_page(|page| page.move_caret(1));
                            true
                        }
                        k if k == VK_HOME.0 => {
                            self.with_imperial_page(ImperialPage::caret_home);
                            true
                        }
                        k if k == VK_END.0 => {
                            self.with_imperial_page(ImperialPage::caret_end);
                            true
                        }
                        k if k == VK_RETURN.0 => {
                            if self.model.commit_imperial_edit() == Some(true) {
                                trace = true;
                                reload = true;
                            }
                            true
                        }
                        k if k == VK_TAB.0 => {
                            if self.model.commit_imperial_edit() == Some(true) {
                                trace = true;
                                reload = true;
                            }
                            self.model.focus = FocusArea::Rows;
                            true
                        }
                        k if k == VK_ESCAPE.0 => {
                            self.model.cancel_imperial_edit();
                            self.model.focus = FocusArea::Rows;
                            true
                        }
                        k if k == VK_F5.0 => {
                            self.model.cancel_imperial_edit();
                            self.model.focus = FocusArea::Rows;
                            self.start_refresh(false);
                            true
                        }
                        _ => false,
                    };
                    if reload {
                        let mastery = self
                            .model
                            .imperial()
                            .map(|page| page.mastery)
                            .unwrap_or(self.model.imperial_mastery);
                        self.model.set_imperial_mastery(mastery);
                        self.start_refresh(false);
                    }
                    if trace {
                        self.trace_page(self.model.page());
                    }
                    if changed {
                        unsafe {
                            let _ = InvalidateRect(Some(self.window), None, false);
                        }
                    }
                    return Some(LRESULT(0));
                }
                if let FocusArea::CpInput(field) = self.model.focus {
                    let digit = digit_value(key);
                    let mut trace = false;
                    let changed = match key {
                        _ if digit.is_some() => {
                            if let Some(digit) = digit {
                                self.with_cp_page(|page| page.type_digit(digit));
                            }
                            true
                        }
                        k if k == VK_BACK.0 => {
                            self.with_cp_page(|page| page.backspace());
                            true
                        }
                        k if k == VK_DELETE.0 => {
                            self.with_cp_page(|page| page.delete());
                            true
                        }
                        k if k == VK_LEFT.0 => {
                            self.with_cp_page(|page| page.move_caret(-1));
                            true
                        }
                        k if k == VK_RIGHT.0 => {
                            self.with_cp_page(|page| page.move_caret(1));
                            true
                        }
                        k if k == VK_HOME.0 => {
                            self.with_cp_page(|page| page.caret_home());
                            true
                        }
                        k if k == VK_END.0 => {
                            self.with_cp_page(|page| page.caret_end());
                            true
                        }
                        k if k == VK_RETURN.0 => {
                            let committed = self.model.commit_cp_edit();
                            if committed == Some(true) {
                                trace = true;
                            }
                            // Keep the field active with a fresh draft so the
                            // user can correct or replace the applied value.
                            if let Some(page) = self.model.cp_page_mut() {
                                page.begin_edit(field);
                            }
                            true
                        }
                        k if k == VK_TAB.0 => {
                            let committed = self.model.commit_cp_edit();
                            if committed == Some(true) {
                                trace = true;
                            }
                            self.model.focus_next();
                            true
                        }
                        k if k == VK_ESCAPE.0 => {
                            self.model.cancel_cp_edit();
                            self.model.focus = FocusArea::Rows;
                            true
                        }
                        k if k == VK_F5.0 => {
                            self.model.cancel_cp_edit();
                            self.model.focus = FocusArea::Rows;
                            self.start_refresh(false);
                            true
                        }
                        _ => false,
                    };
                    if trace {
                        self.trace_page(self.model.page());
                    }
                    if changed {
                        unsafe {
                            let _ = InvalidateRect(Some(self.window), None, false);
                        }
                    }
                    return Some(LRESULT(0));
                }
                let layout = self.layout();
                let visible = layout.visible_rows();
                let mut changed = true;
                let navigation = self.model.focus == FocusArea::Navigation;
                if self.model.section == PlannerSection::Market {
                    let region = match key {
                        k if k == 'N' as u16 => Some("NA"),
                        k if k == 'E' as u16 => Some("EU"),
                        _ => None,
                    };
                    if let Some(region) = region {
                        self.switch_market_region(region);
                        return Some(LRESULT(0));
                    }
                    if key == 'R' as u16 {
                        self.start_refresh(true);
                        return Some(LRESULT(0));
                    }
                    if key == 'L' as u16 {
                        self.start_live_refresh();
                        return Some(LRESULT(0));
                    }
                }
                if self.model.section == PlannerSection::Imperial {
                    let filtered = match key {
                        k if k == 'C' as u16 => {
                            self.with_imperial_page(|page| page.set_kind(ImperialKind::Cooking))
                        }
                        k if k == 'A' as u16 => {
                            self.with_imperial_page(|page| page.set_kind(ImperialKind::Alchemy))
                        }
                        k if k == 'G' as u16 => self.with_imperial_page(ImperialPage::toggle_guru),
                        k if k == 'S' as u16 => self.with_imperial_page(ImperialPage::toggle_sort),
                        _ => false,
                    };
                    if filtered {
                        self.model.clamp_selection();
                        self.model.remember_imperial_filters();
                        self.model.ensure_visible(visible);
                        self.trace_page(self.model.page());
                        unsafe {
                            let _ = InvalidateRect(Some(self.window), None, false);
                        }
                        return Some(LRESULT(0));
                    }
                }
                match key {
                    k if k == VK_UP.0 && navigation => {
                        self.switch_section(self.model.section.next(-1))
                    }
                    k if k == VK_DOWN.0 && navigation => {
                        self.switch_section(self.model.section.next(1))
                    }
                    k if k == VK_UP.0 => self.model.move_selection(-1),
                    k if k == VK_DOWN.0 => self.model.move_selection(1),
                    k if k == VK_HOME.0 && navigation => self.switch_section(PlannerSection::Home),
                    k if k == VK_END.0 && navigation => {
                        self.switch_section(PlannerSection::Workerman)
                    }
                    k if k == VK_HOME.0 => self.model.select_first(),
                    k if k == VK_END.0 => self.model.select_last(),
                    k if k == VK_PRIOR.0 => self.model.move_selection(-(visible.max(1) as isize)),
                    k if k == VK_NEXT.0 => self.model.move_selection(visible.max(1) as isize),
                    k if k == VK_TAB.0 => self.model.focus_next(),
                    k if k == VK_RETURN.0 => {
                        if navigation {
                            self.start_refresh(true);
                        }
                    }
                    k if k == VK_F5.0 => self.start_refresh(false),
                    k if k == VK_ESCAPE.0 => {
                        self.running.store(false, Ordering::SeqCst);
                        unsafe {
                            let _ = DestroyWindow(self.window);
                        }
                        return Some(LRESULT(0));
                    }
                    _ => changed = false,
                }
                if changed {
                    self.model.ensure_visible(visible);
                    unsafe {
                        let _ = InvalidateRect(Some(self.window), None, false);
                    }
                }
                Some(LRESULT(0))
            }
            WM_GETMINMAXINFO => {
                let scale = self.scale;
                let work = monitor_work_area(self.window);
                let max_width = (work.right - work.left).max(320);
                let max_height = (work.bottom - work.top).max(320);
                let info = unsafe { &mut *(lparam.0 as *mut MINMAXINFO) };
                info.ptMinTrackSize = POINT {
                    x: ((MIN_WIDTH * scale) as i32).clamp(320, max_width),
                    y: ((MIN_HEIGHT * scale) as i32).clamp(320, max_height),
                };
                info.ptMaxTrackSize = POINT {
                    x: max_width,
                    y: max_height,
                };
                Some(LRESULT(0))
            }
            WM_DPICHANGED => {
                if lparam.0 == 0 {
                    return Some(LRESULT(0));
                }
                let suggested = unsafe { *(lparam.0 as *const RECT) };
                let work = monitor_work_area_for_rect(&suggested);
                let clamped = clamp_rect(suggested, work);
                unsafe {
                    let _ = SetWindowPos(
                        self.window,
                        None,
                        clamped.left,
                        clamped.top,
                        clamped.right - clamped.left,
                        clamped.bottom - clamped.top,
                        SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                }
                let dpi = unsafe { GetDpiForWindow(self.window) };
                if dpi != 0 {
                    self.scale = dpi as f32 / 96.0;
                }
                let _ = self.refit(true);
                unsafe {
                    let _ = InvalidateRect(Some(self.window), None, false);
                }
                Some(LRESULT(0))
            }
            WM_CLOSE => {
                self.running.store(false, Ordering::SeqCst);
                unsafe {
                    let _ = DestroyWindow(self.window);
                }
                Some(LRESULT(0))
            }
            WM_DESTROY => {
                self.release();
                unsafe {
                    PostQuitMessage(0);
                }
                Some(LRESULT(0))
            }
            _ => None,
        }
    }
}

struct Fonts {
    title: HFONT,
    heading: HFONT,
    body: HFONT,
    small: HFONT,
}

impl Fonts {
    fn new(scale: f32) -> Option<Self> {
        unsafe {
            let title = CreateFontW(
                -((24.0 * scale) as i32),
                0,
                0,
                0,
                700,
                0,
                0,
                0,
                DEFAULT_CHARSET,
                FONT_OUTPUT_PRECISION(0),
                FONT_CLIP_PRECISION(0),
                CLEARTYPE_QUALITY,
                0,
                w!("Segoe UI"),
            );
            let heading = CreateFontW(
                -((20.0 * scale) as i32),
                0,
                0,
                0,
                600,
                0,
                0,
                0,
                DEFAULT_CHARSET,
                FONT_OUTPUT_PRECISION(0),
                FONT_CLIP_PRECISION(0),
                CLEARTYPE_QUALITY,
                0,
                w!("Segoe UI"),
            );
            let body = CreateFontW(
                -((14.0 * scale) as i32),
                0,
                0,
                0,
                400,
                0,
                0,
                0,
                DEFAULT_CHARSET,
                FONT_OUTPUT_PRECISION(0),
                FONT_CLIP_PRECISION(0),
                CLEARTYPE_QUALITY,
                0,
                w!("Segoe UI"),
            );
            let small = CreateFontW(
                -((12.0 * scale) as i32),
                0,
                0,
                0,
                400,
                0,
                0,
                0,
                DEFAULT_CHARSET,
                FONT_OUTPUT_PRECISION(0),
                FONT_CLIP_PRECISION(0),
                CLEARTYPE_QUALITY,
                0,
                w!("Segoe UI"),
            );
            if [title, heading, body, small]
                .iter()
                .any(|font| font.0.is_null())
            {
                for font in [title, heading, body, small] {
                    if !font.0.is_null() {
                        let _ = DeleteObject(font.into());
                    }
                }
                return None;
            }
            Some(Self {
                title,
                heading,
                body,
                small,
            })
        }
    }

    fn delete(&mut self) {
        for font in [self.title, self.heading, self.body, self.small] {
            if !font.0.is_null() {
                let _ = unsafe { DeleteObject(font.into()) };
            }
        }
        self.title = HFONT::default();
        self.heading = HFONT::default();
        self.body = HFONT::default();
        self.small = HFONT::default();
    }
}

struct Painter<'a> {
    dc: HDC,
    fonts: &'a Fonts,
}

impl Painter<'_> {
    fn fill(&self, area: Rect, color: COLORREF) {
        unsafe {
            let brush = CreateSolidBrush(color);
            let rect = to_rect(area);
            FillRect(self.dc, &rect, brush);
            let _ = DeleteObject(brush.into());
        }
    }

    /// Clip text and fills to the table body so a partially visible last row
    /// cannot paint through the footer. The returned state must be restored.
    fn clip(&self, area: Rect) -> i32 {
        unsafe {
            let saved = SaveDC(self.dc);
            let rect = to_rect(area);
            let _ = IntersectClipRect(self.dc, rect.left, rect.top, rect.right, rect.bottom);
            saved
        }
    }

    fn restore(&self, saved: i32) {
        unsafe {
            let _ = RestoreDC(self.dc, saved);
        }
    }

    fn frame(&self, area: Rect, color: COLORREF) {
        unsafe {
            let brush = CreateSolidBrush(color);
            let rect = to_rect(area);
            FrameRect(self.dc, &rect, brush);
            let _ = DeleteObject(brush.into());
        }
    }

    /// Fill one circular wedge with no outline. A polygon fan avoids GDI arc
    /// direction rules and keeps the pie identical at every DPI.
    fn wedge(&self, area: Rect, start: f32, end: f32, color: COLORREF) {
        if end <= start || area.width <= 0.0 || area.height <= 0.0 {
            return;
        }
        unsafe {
            let brush = CreateSolidBrush(color);
            let old_brush = SelectObject(self.dc, brush.into());
            let old_pen = SelectObject(self.dc, GetStockObject(NULL_PEN));
            let rect = to_rect(area);
            let center = POINT {
                x: (rect.left + rect.right) / 2,
                y: (rect.top + rect.bottom) / 2,
            };
            let steps = (((end - start) / 4.0).ceil() as usize).clamp(2, 90);
            let mut points = Vec::with_capacity(steps + 2);
            points.push(center);
            for step in 0..=steps {
                let angle = start + (end - start) * step as f32 / steps as f32;
                points.push(arc_point(rect, angle));
            }
            let _ = Polygon(self.dc, &points);
            SelectObject(self.dc, old_pen);
            SelectObject(self.dc, old_brush);
            let _ = DeleteObject(brush.into());
        }
    }

    fn circle(&self, area: Rect, color: COLORREF) {
        self.wedge(area, 0.0, 360.0, color);
    }

    fn text(
        &self,
        text: &str,
        area: Rect,
        color: COLORREF,
        font: HFONT,
        flags: windows::Win32::Graphics::Gdi::DRAW_TEXT_FORMAT,
    ) {
        unsafe {
            let mut wide: Vec<u16> = text.encode_utf16().collect();
            let mut rect = to_rect(area);
            let previous = SelectObject(self.dc, HGDIOBJ(font.0));
            let _ = SetTextColor(self.dc, color);
            let _ = DrawTextW(self.dc, &mut wide, &mut rect, flags);
            let _ = SelectObject(self.dc, previous);
        }
    }

    /// Physical width of a text prefix, used to place the input caret.
    fn text_width(&self, text: &str, font: HFONT) -> i32 {
        unsafe {
            let wide: Vec<u16> = text.encode_utf16().collect();
            let mut size = SIZE::default();
            let previous = SelectObject(self.dc, HGDIOBJ(font.0));
            let _ = GetTextExtentPoint32W(self.dc, &wide, &mut size);
            let _ = SelectObject(self.dc, previous);
            size.cx
        }
    }
}

fn to_rect(area: Rect) -> RECT {
    RECT {
        left: area.x.round() as i32,
        top: area.y.round() as i32,
        right: area.right().round() as i32,
        bottom: area.bottom().round() as i32,
    }
}

/// One point on the ellipse inside `rect`. Zero degrees is the right edge and
/// positive angles move clockwise on the screen's y-down axis.
fn arc_point(rect: RECT, degrees: f32) -> POINT {
    let radians = degrees.to_radians();
    let center_x = (rect.left + rect.right) as f32 / 2.0;
    let center_y = (rect.top + rect.bottom) as f32 / 2.0;
    let radius_x = (rect.right - rect.left) as f32 / 2.0;
    let radius_y = (rect.bottom - rect.top) as f32 / 2.0;
    POINT {
        x: (center_x + radius_x * radians.cos()) as i32,
        y: (center_y + radius_y * radians.sin()) as i32,
    }
}

/// Map a main-row or numeric-keypad digit to its character. The smoke test
/// posts the same virtual keys that a keyboard sends.
fn digit_value(key: u16) -> Option<char> {
    match key {
        0x30..=0x39 => Some((b'0' + (key - 0x30) as u8) as char),
        0x60..=0x69 => Some((b'0' + (key - 0x60) as u8) as char),
        _ => None,
    }
}

fn table_columns(origin_x: f32, width: f32) -> [(f32, f32); 4] {
    columns_with(origin_x, width, [0.36, 0.23, 0.11, 0.30])
}

fn imperial_table_columns(origin_x: f32, width: f32) -> [(f32, f32); 6] {
    columns_with(origin_x, width, [0.20, 0.09, 0.13, 0.18, 0.20, 0.20])
}

/// Keep the profit labels visible at the minimum window width. A narrow table
/// uses two-line labels; a wide table keeps one line.
fn imperial_table_headers(width: f32, scale: f32) -> [&'static str; 6] {
    if width < 700.0 * scale {
        [
            "ITEM",
            "QTY\nBX",
            "TURN\nIN",
            "BUY\nPROFIT",
            "CRAFT\nPROFIT",
            "BUY\nSTOCK",
        ]
    } else {
        [
            "ITEM",
            "QTY/BX",
            "TURN-IN",
            "BUY PROFIT",
            "CRAFT PROFIT",
            "BUY STOCK",
        ]
    }
}

fn fairy_table_columns(origin_x: f32, width: f32) -> [(f32, f32); 3] {
    columns_with(origin_x, width, [0.54, 0.25, 0.21])
}

fn market_table_columns(origin_x: f32, width: f32) -> [(f32, f32); 5] {
    columns_with(origin_x, width, [0.32, 0.19, 0.13, 0.15, 0.21])
}

fn workerman_table_columns(origin_x: f32, width: f32) -> [(f32, f32); 4] {
    columns_with(origin_x, width, [0.46, 0.24, 0.10, 0.20])
}

fn format_volume(value: Option<f64>) -> String {
    let Some(value) = value.filter(|value| value.is_finite() && *value >= 0.0) else {
        return "—".to_owned();
    };
    if value.fract() == 0.0 {
        format_count(Some(value as i64))
    } else {
        format!("{value:.1}")
    }
}

/// Items consumed for one box. The domain quantity is for the whole run, so a
/// fractional per-box value is normal for a mixed run and is never rounded
/// into a whole item. Display only.
fn per_box_quantity(quantity: i64, boxes: i64) -> String {
    let value = quantity as f64 / boxes.max(1) as f64;
    if value.fract() == 0.0 {
        format_count(Some(value as i64))
    } else {
        format!("{value:.1}")
    }
}

fn format_stock_short(value: Option<f64>) -> String {
    let Some(value) = value.filter(|value| value.is_finite() && *value >= 0.0) else {
        return "Unknown".to_owned();
    };
    if value >= 1_000_000_000.0 {
        format!("{:.2}B", value / 1_000_000_000.0)
    } else if value >= 1_000_000.0 {
        format!("{:.2}M", value / 1_000_000.0)
    } else {
        format_count(Some(value.round() as i64))
    }
}

fn profit_color(profit: Option<f64>) -> COLORREF {
    match profit {
        Some(value) if value < 0.0 => COLOR_GOLD,
        Some(_) => COLOR_TEAL,
        None => COLOR_MUTED,
    }
}

/// The stock state of the buy side when present, otherwise the craft side.
/// Unknown stock never becomes "in stock"; an unpriced row is distinct from a
/// zero-stock row.
fn imperial_stock_state(option: Option<&ImperialOption>) -> (&'static str, COLORREF) {
    let Some(option) = option else {
        return ("—", COLOR_MUTED);
    };
    if option.cost.is_none() {
        return ("UNPRICED", COLOR_MUTED);
    }
    if option.in_stock {
        return ("IN STOCK", COLOR_TEAL);
    }
    if option.stock.is_none() {
        return ("UNKNOWN", COLOR_MUTED);
    }
    ("SHORT", COLOR_GOLD)
}

fn cp_table_columns(origin_x: f32, width: f32) -> [(f32, f32); 6] {
    columns_with(origin_x, width, [0.27, 0.11, 0.11, 0.14, 0.23, 0.14])
}

fn columns_with<const N: usize>(origin_x: f32, width: f32, widths: [f32; N]) -> [(f32, f32); N] {
    let mut columns = [(0.0, 0.0); N];
    let mut x = origin_x;
    for (index, fraction) in widths.iter().enumerate() {
        let column_width = width * fraction;
        columns[index] = (x, column_width);
        x += column_width;
    }
    columns
}

fn work_area(monitor: HMONITOR) -> RECT {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if unsafe { GetMonitorInfoW(monitor, &mut info) }.as_bool() {
        info.rcWork
    } else {
        RECT {
            left: 0,
            top: 0,
            right: 1280,
            bottom: 720,
        }
    }
}

fn monitor_work_area(window: HWND) -> RECT {
    unsafe { work_area(MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST)) }
}

fn monitor_work_area_for_rect(rect: &RECT) -> RECT {
    unsafe { work_area(MonitorFromRect(rect, MONITOR_DEFAULTTONEAREST)) }
}

fn clamp_rect(rect: RECT, work: RECT) -> RECT {
    let max_width = (work.right - work.left).max(1);
    let max_height = (work.bottom - work.top).max(1);
    let width = (rect.right - rect.left).max(1).min(max_width);
    let height = (rect.bottom - rect.top).max(1).min(max_height);
    let x = rect
        .left
        .max(work.left)
        .min((work.right - width).max(work.left));
    let y = rect
        .top
        .max(work.top)
        .min((work.bottom - height).max(work.top));
    RECT {
        left: x,
        top: y,
        right: x + width,
        bottom: y + height,
    }
}

fn fit_to_work_area(window: HWND) {
    let mut rect = RECT::default();
    if unsafe { GetWindowRect(window, &mut rect) }.is_err() {
        return;
    }
    let clamped = clamp_rect(rect, monitor_work_area(window));
    unsafe {
        let _ = SetWindowPos(
            window,
            None,
            clamped.left,
            clamped.top,
            clamped.right - clamped.left,
            clamped.bottom - clamped.top,
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

fn category_color(category: &str) -> COLORREF {
    match category {
        "Huge Drop" => COLOR_GOLD,
        "Treasure" => COLOR_TEAL,
        "Spotlight" => COLOR_BLUE,
        _ => COLOR_ACCENT,
    }
}

fn detail_scroll_offset(current: usize, steps: i16, max: usize) -> usize {
    (current as isize - steps as isize).clamp(0, max as isize) as usize
}

fn workerman_detail_line_count(row: &WorkermanRow, has_note: bool) -> usize {
    10 + usize::from(row.outputs.is_empty())
        + row.outputs.len()
        + usize::from(row.error.is_some() || !row.status.is_empty())
        + usize::from(has_note)
}

fn workerman_detail_max_scroll_for(body_height: f32, lines: usize, scale: f32) -> usize {
    let line_height = (17.0 * scale).max(f32::EPSILON);
    let mut visible = (body_height.max(0.0) / line_height).floor() as usize;
    if lines > visible {
        visible = visible.saturating_sub(1);
    }
    lines.saturating_sub(visible)
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe {
        let pointer = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut PlannerApp;
        if !pointer.is_null() {
            let app = &mut *pointer;
            if let Some(result) = app.handle(hwnd, message, wparam, lparam) {
                return result;
            }
        }
        DefWindowProcW(hwnd, message, wparam, lparam)
    }
}

#[cfg(test)]
mod tests {
    use super::{
        clamp_rect, detail_scroll_offset, fairy_table_columns, imperial_table_columns,
        imperial_table_headers, market_table_columns, table_columns, workerman_detail_line_count,
        workerman_detail_max_scroll_for,
    };
    use crate::planner::{PlannerLayout, PlannerSection, WorkermanRow};
    use serde_json::json;
    use windows::Win32::Foundation::RECT;

    #[test]
    fn table_columns_start_at_the_table_origin() {
        let columns = table_columns(274.0, 500.0);
        assert_eq!(columns[0].0, 274.0);
        assert_eq!(columns[1].0, 274.0 + 500.0 * 0.36);
        assert_eq!(columns[2].0, 274.0 + 500.0 * 0.59);
        assert_eq!(columns[3].0, 274.0 + 500.0 * 0.70);
        assert!((columns[3].0 + columns[3].1 - (274.0 + 500.0)).abs() < 0.001);
    }

    #[test]
    fn imperial_profit_headers_have_room_at_both_review_sizes() {
        for (width, height) in [(1024.0, 700.0), (1920.0, 1080.0)] {
            let layout = PlannerLayout::for_size(width, height, 1.0);
            let columns = imperial_table_columns(layout.table.x, layout.table.width);
            assert!(
                columns[0].1 - 16.0 >= 64.0,
                "item column at {width} is too narrow"
            );
            assert!(
                columns[1].1 - 16.0 >= 20.0,
                "quantity column at {width} is too narrow"
            );
            assert!(
                columns[2].1 - 16.0 >= 36.0,
                "turn-in column at {width} is too narrow"
            );
            assert!(
                columns[3].1 - 16.0 >= 60.0,
                "BUY PROFIT at {width} is too narrow"
            );
            assert!(
                columns[4].1 - 16.0 >= 68.0,
                "CRAFT PROFIT at {width} is too narrow"
            );
            assert!(
                columns[5].1 - 16.0 >= 64.0,
                "UNKNOWN and BUY STOCK at {width} are too narrow"
            );
            let headers = imperial_table_headers(layout.table.width, 1.0);
            assert!(headers[3].contains("PROFIT"));
            assert!(headers[4].contains("PROFIT"));
            assert!(
                (columns[5].0 + columns[5].1 - layout.table.right()).abs() < 0.001,
                "Imperial columns must end at the table edge"
            );
        }
    }

    #[test]
    fn market_columns_keep_the_compact_text_visible() {
        for (width, height) in [(1024.0, 700.0), (1120.0, 720.0)] {
            let layout = PlannerLayout::for_size(width, height, 1.0);
            let columns = market_table_columns(layout.table.x, layout.table.width);
            assert!(
                columns[0].1 - 16.0 >= 120.0,
                "item column at {width} is too narrow"
            );
            assert!(
                columns[1].1 - 16.0 >= 60.0,
                "price column at {width} cannot show UNKNOWN"
            );
            assert!(
                columns[3].1 - 16.0 >= 44.0,
                "volume column at {width} is too narrow"
            );
            assert!(
                columns[4].1 - 16.0 >= 73.0,
                "updated column at {width} is too narrow"
            );
            assert!(
                (columns[4].0 + columns[4].1 - layout.table.right()).abs() < 0.001,
                "market columns must end at the table edge"
            );
        }
    }

    #[test]
    fn fairy_columns_and_the_sixth_nav_item_fit_at_the_minimum() {
        for (width, height) in [(1024.0, 700.0), (1920.0, 1080.0)] {
            let layout = PlannerLayout::for_size(width, height, 1.0);
            let columns = fairy_table_columns(layout.table.x, layout.table.width);
            assert!(
                columns[0].1 - 16.0 >= 140.0,
                "treasure name at {width} is too narrow"
            );
            assert!(
                columns[1].1 - 16.0 >= 60.0,
                "rarity at {width} is too narrow"
            );
            assert!(
                columns[2].1 - 16.0 >= 44.0,
                "part count at {width} is too narrow"
            );
            assert!(
                (columns[2].0 + columns[2].1 - layout.table.right()).abs() < 0.001,
                "Fairy columns must end at the table edge"
            );
            let last = layout.nav_item(PlannerSection::Workerman);
            assert!(last.height > 0.0);
            assert!(last.bottom() < layout.nav.bottom());
            assert!(last.right() <= layout.nav.right());
        }
    }

    #[test]
    fn detail_scroll_steps_clamp_at_both_ends() {
        assert_eq!(detail_scroll_offset(0, 1, 10), 0);
        assert_eq!(detail_scroll_offset(0, -1, 10), 1);
        assert_eq!(detail_scroll_offset(10, -1, 10), 10);
        assert_eq!(detail_scroll_offset(10, 1, 10), 9);
        assert_eq!(detail_scroll_offset(5, 2, 10), 3);
        assert_eq!(detail_scroll_offset(5, -2, 10), 7);
        assert_eq!(detail_scroll_offset(5, 1, 0), 0);
    }

    #[test]
    fn workerman_detail_scroll_counts_outputs_and_reserves_a_hint_line() {
        let row = WorkermanRow::from_model(
            &json!({"id": "1", "name": "Job"}),
            None,
            Some("model failed".to_owned()),
        );
        assert_eq!(workerman_detail_line_count(&row, false), 12);
        assert_eq!(workerman_detail_line_count(&row, true), 13);
        assert_eq!(workerman_detail_max_scroll_for(100.0, 13, 1.0), 9);
        assert_eq!(workerman_detail_max_scroll_for(100.0, 13, 2.0), 12);
        assert_eq!(workerman_detail_max_scroll_for(1000.0, 13, 1.0), 0);
    }

    #[test]
    fn a_window_is_clamped_to_the_work_area() {
        let work = RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1040,
        };
        let too_large = RECT {
            left: -100,
            top: -100,
            right: 2200,
            bottom: 1600,
        };
        let clamped = clamp_rect(too_large, work);
        assert_eq!(clamped.left, 0);
        assert_eq!(clamped.top, 0);
        assert_eq!(clamped.right, 1920);
        assert_eq!(clamped.bottom, 1040);

        let inside = RECT {
            left: 100,
            top: 100,
            right: 900,
            bottom: 700,
        };
        assert_eq!(clamp_rect(inside, work), inside);
    }
}

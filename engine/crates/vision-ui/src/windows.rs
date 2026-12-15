//! The Win32 message loop, tray icon, click-through HUD and settings window.
//!
//! This module is deliberately Win32-only and presentation-only. The bridge,
//! reader and profile are owned by the caller; the shell reads a [`Host`]
//! snapshot and never blocks the message loop on OCR or SQLite work.
//!
//! The four global shortcuts are read from `bindings` in
//! `shell-settings.json`; see [`crate::settings`] for the accepted syntax. A
//! binding that is invalid, duplicated or already taken by another application
//! is skipped with a diagnostic and the shell keeps running.

use crate::model::{Anchor, Host, LootCommand, hud_lines};
use crate::settings::{self, Settings};
use crate::{Options, UiError};
use std::ffi::c_void;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CLEARTYPE_QUALITY, CreateFontW, CreateSolidBrush, DEFAULT_CHARSET, DT_END_ELLIPSIS,
    DT_LEFT, DT_NOPREFIX, DT_SINGLELINE, DeleteObject, DrawTextW, EndPaint, FONT_CLIP_PRECISION,
    FONT_OUTPUT_PRECISION, FillRect, FrameRect, HGDIOBJ, InvalidateRect, PAINTSTRUCT, SelectObject,
    SetBkMode, SetTextColor, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{BST_CHECKED, BST_UNCHECKED};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForSystem, GetDpiForWindow,
    SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    HOT_KEY_MODIFIERS, RegisterHotKey, SetFocus, UnregisterHotKey,
};
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, BM_SETCHECK, CreateIcon, CreatePopupMenu, CreateWindowExW, DefWindowProcW,
    DestroyIcon, DestroyMenu, DestroyWindow, DispatchMessageW, GWLP_USERDATA, GetClientRect,
    GetCursorPos, GetSystemMetrics, GetWindowLongPtrW, HICON, HWND_TOPMOST, IDI_APPLICATION,
    IsDialogMessageW, IsWindowVisible, KillTimer, LWA_ALPHA, LoadIconW, MF_CHECKED, MF_GRAYED,
    MF_SEPARATOR, MF_STRING, MF_UNCHECKED, MSG, MSG_WAIT_FOR_MULTIPLE_OBJECTS_EX_FLAGS,
    MsgWaitForMultipleObjectsEx, PM_REMOVE, PeekMessageW, PostMessageW, QS_ALLINPUT,
    RegisterClassW, RegisterWindowMessageW, SW_HIDE, SW_SHOW, SW_SHOWNA, SWP_NOACTIVATE,
    SWP_NOZORDER, SetForegroundWindow, SetLayeredWindowAttributes, SetTimer, SetWindowLongPtrW,
    SetWindowPos, ShowWindow, TPM_NONOTIFY, TPM_RETURNCMD, TrackPopupMenu, TranslateMessage,
    WINDOW_EX_STYLE, WINDOW_STYLE, WM_APP, WM_CLOSE, WM_COMMAND, WM_DPICHANGED, WM_ERASEBKGND,
    WM_HOTKEY, WM_LBUTTONUP, WM_NULL, WM_PAINT, WM_QUIT, WM_RBUTTONUP, WM_TIMER, WNDCLASSW,
    WS_CHILD, WS_EX_CONTROLPARENT, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_OVERLAPPED, WS_OVERLAPPEDWINDOW, WS_POPUP, WS_TABSTOP,
    WS_VISIBLE,
};
use windows::Win32::UI::WindowsAndMessaging::{HMENU, SendMessageW, SetWindowTextW, WM_SETFONT};
use windows::core::{PCWSTR, w};

const CLASS_NAME: PCWSTR = w!("BdoVisionNativeShell");
const HUD_TITLE: PCWSTR = w!("BDO Vision HUD");
const SETTINGS_TITLE: PCWSTR = w!("BDO Vision settings");
const TRAY_ID: u32 = 1;
const WM_TRAY: u32 = WM_APP + 1;
const TIMER_ID: usize = 1;
const HUD_WIDTH: i32 = 300;
const HUD_HEIGHT: i32 = 96;
const ID_HUD: usize = 101;
const ID_HOTKEYS: usize = 102;
const ID_OPACITY: usize = 103;
const ID_RESET: usize = 104;
const ID_CLOSE: usize = 105;
const ID_INFO: usize = 106;
const ID_LOOT_START: usize = 107;
const ID_LOOT_PAUSE: usize = 108;
const ID_LOOT_STOP: usize = 109;
const ID_SHOW_HUD: usize = 201;
const ID_DASHBOARD: usize = 202;
const ID_PLANNER: usize = 203;
const ID_SETTINGS: usize = 204;
const ID_EXIT: usize = 205;
const HOTKEY_HUD: i32 = 1;
const HOTKEY_SETTINGS: i32 = 2;
const HOTKEY_DASHBOARD: i32 = 3;
const HOTKEY_QUIT: i32 = 4;
const BS_AUTOCHECKBOX: WINDOW_STYLE = WINDOW_STYLE(0x0000_0003);

pub fn run(
    host: Arc<dyn Host>,
    settings: Settings,
    settings_path: PathBuf,
    running: Arc<AtomicBool>,
    options: Options,
) -> Result<(), UiError> {
    unsafe {
        // Per-monitor awareness keeps the HUD physically sized on scaled
        // displays; a failure is harmless on old Windows versions.
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let mut shell = Shell::new(host, settings, settings_path, running, options)?;
    if let Err(error) = shell.start() {
        shell.shutdown();
        return Err(error);
    }
    shell.run_loop();
    shell.shutdown();
    Ok(())
}

struct Shell {
    host: Arc<dyn Host>,
    running: Arc<AtomicBool>,
    settings: Settings,
    settings_path: PathBuf,
    options: Options,
    started_at: Instant,
    window: HWND,
    hud: HWND,
    settings_window: HWND,
    tray_added: bool,
    tray_icon: HICON,
    custom_icon: bool,
    taskbar_created: u32,
    instance: HINSTANCE,
    settings_font: HGDIOBJ,
    settings_scale: f32,
    hud_check: HWND,
    hotkeys_check: HWND,
    opacity_button: HWND,
    info_label: HWND,
}

impl Shell {
    fn new(
        host: Arc<dyn Host>,
        settings: Settings,
        settings_path: PathBuf,
        running: Arc<AtomicBool>,
        options: Options,
    ) -> Result<Self, UiError> {
        unsafe {
            let module = GetModuleHandleW(None)
                .map_err(|error| UiError::Windows(format!("GetModuleHandleW: {error}")))?;
            let instance = HINSTANCE(module.0);
            let taskbar_created = RegisterWindowMessageW(w!("TaskbarCreated"));
            let dpi = GetDpiForSystem();
            let settings_scale = if dpi == 0 { 1.0 } else { dpi as f32 / 96.0 };
            let class = WNDCLASSW {
                lpfnWndProc: Some(wnd_proc),
                hInstance: instance,
                lpszClassName: CLASS_NAME,
                ..Default::default()
            };
            if RegisterClassW(&class) == 0 {
                return Err(UiError::Windows("RegisterClassW failed".to_owned()));
            }
            let window = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                CLASS_NAME,
                w!("BDO Vision"),
                WS_OVERLAPPED,
                0,
                0,
                1,
                1,
                None,
                None,
                Some(instance),
                None,
            )
            .map_err(|error| UiError::Windows(format!("create shell window: {error}")))?;
            let font = CreateFontW(
                -(16.0 * settings_scale) as i32,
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
            let mut settings = settings.normalized();
            if !options.hud {
                // A diagnostic `--no-hud` start still has the preference on by
                // default; reflect the actual surface so the first toggle shows
                // the HUD instead of silently turning a non-existent window off.
                settings.hud = false;
            }
            let shell = Self {
                host,
                running,
                settings,
                settings_path,
                options,
                started_at: Instant::now(),
                window,
                hud: HWND::default(),
                settings_window: HWND::default(),
                tray_added: false,
                tray_icon: HICON::default(),
                custom_icon: false,
                taskbar_created,
                instance,
                settings_font: HGDIOBJ(font.0),
                settings_scale,
                hud_check: HWND::default(),
                hotkeys_check: HWND::default(),
                opacity_button: HWND::default(),
                info_label: HWND::default(),
            };
            Ok(shell)
        }
    }

    fn start(&mut self) -> Result<(), UiError> {
        unsafe {
            // The pointer must be taken after the Shell reaches its final
            // stack slot; `new` returns the value by move.
            SetWindowLongPtrW(self.window, GWLP_USERDATA, self as *mut Self as isize);
            if self.options.tray {
                self.add_tray()?;
            }
            if self.options.hud && self.settings.hud {
                self.create_hud()?;
            }
            self.register_hotkeys();
            if SetTimer(Some(self.window), TIMER_ID, 500, None) == 0 {
                eprintln!("desktop: could not start the HUD refresh timer");
            }
            if self.options.open_settings {
                self.show_settings();
            }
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
                // The settings surface uses normal child controls. Route its
                // keyboard messages through the dialog manager for Tab,
                // Shift+Tab, Space and Enter traversal.
                if self.settings_visible()
                    && unsafe { IsDialogMessageW(self.settings_window, &message).as_bool() }
                {
                    continue;
                }
                unsafe {
                    let _ = TranslateMessage(&message);
                    DispatchMessageW(&message);
                }
            }
            if self
                .options
                .run_for
                .is_some_and(|limit| self.started_at.elapsed() >= limit)
            {
                self.running.store(false, Ordering::SeqCst);
            }
            if !saw_message {
                // Wait for input or the next lifecycle check instead of
                // spinning. The HUD refresh timer wakes this at its normal
                // cadence, and tray/hotkey/settings input wakes it immediately.
                let _ = unsafe {
                    MsgWaitForMultipleObjectsEx(
                        None,
                        250,
                        QS_ALLINPUT,
                        MSG_WAIT_FOR_MULTIPLE_OBJECTS_EX_FLAGS(0),
                    )
                };
            }
        }
    }

    fn settings_visible(&self) -> bool {
        !self.settings_window.0.is_null()
            && unsafe { IsWindowVisible(self.settings_window).as_bool() }
    }

    fn shutdown(&mut self) {
        unsafe {
            let _ = KillTimer(Some(self.window), TIMER_ID);
            self.remove_tray();
            self.unregister_hotkeys();
            for window in [self.settings_window, self.hud, self.window] {
                if !window.0.is_null() {
                    let _ = DestroyWindow(window);
                }
            }
            if !self.settings_font.0.is_null() {
                let _ = DeleteObject(self.settings_font);
                self.settings_font = HGDIOBJ::default();
            }
            if self.custom_icon && !self.tray_icon.0.is_null() {
                let _ = DestroyIcon(self.tray_icon);
                self.tray_icon = HICON::default();
            }
        }
    }

    fn quit(&mut self) {
        self.running.store(false, Ordering::SeqCst);
    }

    fn add_tray(&mut self) -> Result<(), UiError> {
        unsafe {
            if self.custom_icon && !self.tray_icon.0.is_null() {
                let _ = DestroyIcon(self.tray_icon);
                self.tray_icon = HICON::default();
                self.custom_icon = false;
            }
            let (icon, custom) = match make_tray_icon() {
                Some(icon) => (icon, true),
                None => (
                    LoadIconW(None, IDI_APPLICATION)
                        .map_err(|error| UiError::Windows(format!("load tray icon: {error}")))?,
                    false,
                ),
            };
            self.tray_icon = icon;
            self.custom_icon = custom;
            let mut data = NOTIFYICONDATAW {
                cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: self.window,
                uID: TRAY_ID,
                uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
                uCallbackMessage: WM_TRAY,
                hIcon: icon,
                ..Default::default()
            };
            copy_wide(&mut data.szTip, "BDO Vision");
            if !Shell_NotifyIconW(NIM_ADD, &data).as_bool() {
                return Err(UiError::Windows(
                    "Shell_NotifyIconW(NIM_ADD) failed".to_owned(),
                ));
            }
            self.tray_added = true;
            Ok(())
        }
    }

    fn remove_tray(&mut self) {
        if !self.tray_added {
            return;
        }
        unsafe {
            let data = NOTIFYICONDATAW {
                cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: self.window,
                uID: TRAY_ID,
                ..Default::default()
            };
            let _ = Shell_NotifyIconW(NIM_DELETE, &data);
        }
        self.tray_added = false;
    }

    fn create_hud(&mut self) -> Result<(), UiError> {
        if !self.hud.0.is_null() {
            return Ok(());
        }
        unsafe {
            let ex = WS_EX_LAYERED
                | WS_EX_TRANSPARENT
                | WS_EX_TOOLWINDOW
                | WS_EX_TOPMOST
                | WS_EX_NOACTIVATE;
            let hud = CreateWindowExW(
                ex,
                CLASS_NAME,
                HUD_TITLE,
                WS_POPUP,
                0,
                0,
                HUD_WIDTH,
                HUD_HEIGHT,
                None,
                None,
                Some(self.instance),
                None,
            )
            .map_err(|error| UiError::Windows(format!("create HUD: {error}")))?;
            self.hud = hud;
            SetWindowLongPtrW(hud, GWLP_USERDATA, self as *mut Self as isize);
            SetLayeredWindowAttributes(hud, COLORREF(0), self.settings.alpha(), LWA_ALPHA)
                .map_err(|error| UiError::Windows(format!("set HUD opacity: {error}")))?;
            self.position_hud();
            let _ = ShowWindow(hud, SW_SHOWNA);
            Ok(())
        }
    }

    fn position_hud(&self) {
        if self.hud.0.is_null() {
            return;
        }
        let snapshot = self.host.snapshot();
        let anchor = snapshot.anchor;
        let (x, y, width, height) = hud_rect(anchor, self.hud);
        unsafe {
            let _ = SetWindowPos(
                self.hud,
                Some(HWND_TOPMOST),
                x,
                y,
                width,
                height,
                SWP_NOACTIVATE,
            );
        }
    }

    fn apply_hud(&mut self) {
        if self.settings.hud {
            if let Err(error) = self.create_hud() {
                eprintln!("desktop: could not show HUD: {error}");
                self.settings.hud = false;
                return;
            }
            unsafe {
                let _ = SetLayeredWindowAttributes(
                    self.hud,
                    COLORREF(0),
                    self.settings.alpha(),
                    LWA_ALPHA,
                );
                self.position_hud();
                let _ = ShowWindow(
                    self.hud,
                    if self.settings_visible() {
                        SW_HIDE
                    } else {
                        SW_SHOWNA
                    },
                );
                let _ = InvalidateRect(Some(self.hud), None, false);
            }
        } else if !self.hud.0.is_null() {
            unsafe {
                let _ = ShowWindow(self.hud, SW_HIDE);
            }
        }
    }

    fn paint_hud(&self) {
        if self.hud.0.is_null() {
            return;
        }
        unsafe {
            let mut paint = PAINTSTRUCT::default();
            let dc = BeginPaint(self.hud, &mut paint);
            let mut area = RECT::default();
            if GetClientRect(self.hud, &mut area).is_err() {
                let _ = EndPaint(self.hud, &paint);
                return;
            }
            let snapshot = self.host.snapshot();
            let lines = hud_lines(&snapshot);
            let dpi = GetDpiForWindow(self.hud);
            let scale = if dpi == 0 { 1.0 } else { dpi as f32 / 96.0 };
            let pad = (14.0 * scale) as i32;
            let background = CreateSolidBrush(COLORREF(0x001f_1816));
            FillRect(dc, &area, background);
            let _ = DeleteObject(background.into());
            let border = CreateSolidBrush(COLORREF(0x0060_5a50));
            FrameRect(dc, &area, border);
            let _ = DeleteObject(border.into());
            let font = CreateFontW(
                -(14.0 * scale) as i32,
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
            let previous = SelectObject(dc, HGDIOBJ(font.0));
            let _ = SetBkMode(dc, TRANSPARENT);
            let _ = SetTextColor(dc, COLORREF(0x00b4_c846));
            draw_text(
                dc,
                &lines.title,
                RECT {
                    left: pad,
                    top: (8.0 * scale) as i32,
                    right: area.right - pad,
                    bottom: (27.0 * scale) as i32,
                },
            );
            let _ = SetTextColor(dc, COLORREF(0x00f0_f0f0));
            draw_text(
                dc,
                &lines.primary,
                RECT {
                    left: pad,
                    top: (26.0 * scale) as i32,
                    right: area.right - pad,
                    bottom: (51.0 * scale) as i32,
                },
            );
            let _ = SetTextColor(dc, COLORREF(0x00b6_afaa));
            draw_text(
                dc,
                &lines.secondary,
                RECT {
                    left: pad,
                    top: (51.0 * scale) as i32,
                    right: area.right - pad,
                    bottom: (70.0 * scale) as i32,
                },
            );
            let _ = SetTextColor(dc, COLORREF(0x006c_c8b8));
            draw_text(
                dc,
                &lines.footer,
                RECT {
                    left: pad,
                    top: (72.0 * scale) as i32,
                    right: area.right - pad,
                    bottom: (90.0 * scale) as i32,
                },
            );
            let _ = SelectObject(dc, previous);
            let _ = DeleteObject(font.into());
            let _ = EndPaint(self.hud, &paint);
        }
    }

    fn register_hotkeys(&mut self) {
        unsafe {
            self.unregister_hotkeys();
            if !self.settings.hotkeys {
                return;
            }
            let hotkeys = self.settings.bindings.hotkeys();
            let names = [
                &self.settings.bindings.hud,
                &self.settings.bindings.settings,
                &self.settings.bindings.dashboard,
                &self.settings.bindings.quit,
            ];
            for (index, id) in [HOTKEY_HUD, HOTKEY_SETTINGS, HOTKEY_DASHBOARD, HOTKEY_QUIT]
                .into_iter()
                .enumerate()
            {
                let name = names[index];
                let Some(hotkey) = hotkeys[index] else {
                    eprintln!(
                        "desktop: hotkey {name} is invalid or duplicated; continuing without it"
                    );
                    continue;
                };
                if RegisterHotKey(
                    Some(self.window),
                    id,
                    HOT_KEY_MODIFIERS(hotkey.registration_modifiers()),
                    hotkey.key,
                )
                .is_err()
                {
                    eprintln!("desktop: hotkey {name} is already in use; continuing without it");
                }
            }
        }
    }

    fn unregister_hotkeys(&mut self) {
        unsafe {
            for id in [HOTKEY_HUD, HOTKEY_SETTINGS, HOTKEY_DASHBOARD, HOTKEY_QUIT] {
                let _ = UnregisterHotKey(Some(self.window), id);
            }
        }
    }

    fn show_settings(&mut self) {
        if self.settings_window.0.is_null()
            && let Err(error) = self.create_settings()
        {
            eprintln!("desktop: could not create settings window: {error}");
            return;
        }
        self.sync_settings_controls();
        unsafe {
            let _ = ShowWindow(self.settings_window, SW_SHOW);
            let _ = SetForegroundWindow(self.settings_window);
            let _ = SetFocus(Some(self.hud_check));
            if !self.hud.0.is_null() {
                let _ = ShowWindow(self.hud, SW_HIDE);
            }
        }
    }

    fn hide_settings(&mut self) {
        if self.settings_window.0.is_null() {
            return;
        }
        unsafe {
            let _ = ShowWindow(self.settings_window, SW_HIDE);
            if !self.hud.0.is_null() && self.settings.hud {
                let _ = ShowWindow(self.hud, SW_SHOWNA);
            }
        }
    }

    fn create_settings(&mut self) -> Result<(), UiError> {
        unsafe {
            let window = CreateWindowExW(
                WS_EX_CONTROLPARENT,
                CLASS_NAME,
                SETTINGS_TITLE,
                WS_OVERLAPPEDWINDOW,
                (180.0 * self.settings_scale) as i32,
                (140.0 * self.settings_scale) as i32,
                (500.0 * self.settings_scale) as i32,
                (320.0 * self.settings_scale) as i32,
                Some(self.window),
                None,
                Some(self.instance),
                None,
            )
            .map_err(|error| UiError::Windows(format!("create settings window: {error}")))?;
            self.settings_window = window;
            SetWindowLongPtrW(window, GWLP_USERDATA, self as *mut Self as isize);
            let built: Result<(), UiError> = (|| {
                let label = self.control(
                    w!("STATIC"),
                    w!("BDO Vision native shell"),
                    WINDOW_STYLE(0),
                    0,
                    false,
                    (18, 16, 440, 24),
                )?;
                let info = self.control(
                    w!("STATIC"),
                    w!(""),
                    WINDOW_STYLE(0),
                    ID_INFO,
                    false,
                    (18, 44, 440, 48),
                )?;
                let hud = self.control(
                    w!("BUTTON"),
                    w!("Show status HUD"),
                    BS_AUTOCHECKBOX,
                    ID_HUD,
                    true,
                    (18, 110, 220, 26),
                )?;
                let hotkeys = self.control(
                    w!("BUTTON"),
                    w!("Global hotkeys  (edit bindings in shell-settings.json)"),
                    BS_AUTOCHECKBOX,
                    ID_HOTKEYS,
                    true,
                    (18, 142, 440, 26),
                )?;
                let opacity = self.control(
                    w!("BUTTON"),
                    w!("HUD opacity"),
                    WINDOW_STYLE(0),
                    ID_OPACITY,
                    true,
                    (18, 184, 190, 30),
                )?;
                let reset = self.control(
                    w!("BUTTON"),
                    w!("Reset"),
                    WINDOW_STYLE(0),
                    ID_RESET,
                    true,
                    (222, 184, 100, 30),
                )?;
                let close = self.control(
                    w!("BUTTON"),
                    w!("Close"),
                    WINDOW_STYLE(0),
                    ID_CLOSE,
                    true,
                    (334, 184, 124, 30),
                )?;
                self.hud_check = hud;
                self.hotkeys_check = hotkeys;
                self.opacity_button = opacity;
                self.info_label = info;
                let mut loot_controls = Vec::new();
                if self.host.loot_state().enabled() {
                    loot_controls.push(self.control(
                        w!("BUTTON"),
                        w!("Start loot capture"),
                        WINDOW_STYLE(0),
                        ID_LOOT_START,
                        true,
                        (18, 226, 140, 30),
                    )?);
                    loot_controls.push(self.control(
                        w!("BUTTON"),
                        w!("Pause / resume"),
                        WINDOW_STYLE(0),
                        ID_LOOT_PAUSE,
                        true,
                        (168, 226, 140, 30),
                    )?);
                    loot_controls.push(self.control(
                        w!("BUTTON"),
                        w!("Stop loot capture"),
                        WINDOW_STYLE(0),
                        ID_LOOT_STOP,
                        true,
                        (318, 226, 140, 30),
                    )?);
                }
                for control in [label, info, hud, hotkeys, opacity, reset, close]
                    .into_iter()
                    .chain(loot_controls)
                {
                    let _ = SendMessageW(
                        control,
                        WM_SETFONT,
                        Some(WPARAM(self.settings_font.0 as usize)),
                        Some(LPARAM(1)),
                    );
                }
                self.sync_settings_controls();
                Ok(())
            })();
            if let Err(error) = built {
                let _ = DestroyWindow(window);
                self.settings_window = HWND::default();
                self.hud_check = HWND::default();
                self.hotkeys_check = HWND::default();
                self.opacity_button = HWND::default();
                self.info_label = HWND::default();
                return Err(error);
            }
            Ok(())
        }
    }

    fn control(
        &self,
        class: PCWSTR,
        text: PCWSTR,
        style: WINDOW_STYLE,
        id: usize,
        tabstop: bool,
        (x, y, width, height): (i32, i32, i32, i32),
    ) -> Result<HWND, UiError> {
        unsafe {
            let scale = self.settings_scale;
            let x = (x as f32 * scale) as i32;
            let y = (y as f32 * scale) as i32;
            let width = (width as f32 * scale) as i32;
            let height = (height as f32 * scale) as i32;
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                class,
                text,
                WS_CHILD | WS_VISIBLE | if tabstop { WS_TABSTOP } else { WINDOW_STYLE(0) } | style,
                x,
                y,
                width,
                height,
                Some(self.settings_window),
                Some(HMENU(id as *mut c_void)),
                Some(self.instance),
                None,
            )
            .map_err(|error| UiError::Windows(format!("create settings control: {error}")))
        }
    }

    fn sync_settings_controls(&self) {
        if self.settings_window.0.is_null() {
            return;
        }
        unsafe {
            let _ = SendMessageW(
                self.hud_check,
                BM_SETCHECK,
                Some(WPARAM(if self.settings.hud {
                    BST_CHECKED.0 as usize
                } else {
                    BST_UNCHECKED.0 as usize
                })),
                Some(LPARAM(0)),
            );
            let _ = SendMessageW(
                self.hotkeys_check,
                BM_SETCHECK,
                Some(WPARAM(if self.settings.hotkeys {
                    BST_CHECKED.0 as usize
                } else {
                    BST_UNCHECKED.0 as usize
                })),
                Some(LPARAM(0)),
            );
            set_text(
                self.opacity_button,
                &format!("HUD opacity: {}%", self.settings.opacity),
            );
            let snapshot = self.host.snapshot();
            let tool = snapshot
                .active_tool()
                .map(|tool| format!("{} · {} / {}", tool.name, tool.current, tool.maximum))
                .unwrap_or_else(|| snapshot.detail.clone());
            set_text(
                self.info_label,
                &format!(
                    "Bridge {}\r\n{} · {}{}",
                    snapshot.bridge_url,
                    snapshot.stage,
                    tool,
                    if self.host.loot_state().enabled() {
                        format!(" · loot {}", self.host.loot_state().label())
                    } else {
                        String::new()
                    }
                ),
            );
        }
    }

    fn save_settings(&self) {
        if let Err(error) = settings::save(&self.settings_path, &self.settings) {
            eprintln!("desktop: could not save settings: {error}");
        }
    }

    fn toggle_hud(&mut self) {
        // With `--no-hud` no HWND exists while the preference still says on;
        // the first hotkey/tray click must create the HUD, not turn it off.
        let enabled = hud_toggle_target(!self.hud.0.is_null(), self.settings.hud);
        self.set_hud(enabled);
    }

    fn set_hud(&mut self, enabled: bool) {
        self.settings.hud = enabled;
        self.apply_hud();
        self.save_settings();
        self.sync_settings_controls();
    }

    fn set_hotkeys(&mut self, enabled: bool) {
        self.settings.hotkeys = enabled;
        self.register_hotkeys();
        self.save_settings();
        self.sync_settings_controls();
    }

    fn cycle_opacity(&mut self) {
        self.settings.opacity = self.settings.next_opacity();
        self.apply_hud();
        self.save_settings();
        self.sync_settings_controls();
    }

    fn reset_settings(&mut self) {
        self.settings = Settings::default();
        self.apply_hud();
        self.register_hotkeys();
        self.save_settings();
        self.sync_settings_controls();
    }

    fn command(&mut self, id: usize) {
        match id {
            ID_HUD | ID_SHOW_HUD => self.toggle_hud(),
            ID_HOTKEYS => self.set_hotkeys(!self.settings.hotkeys),
            ID_OPACITY => self.cycle_opacity(),
            ID_RESET => self.reset_settings(),
            ID_CLOSE => self.hide_settings(),
            ID_SETTINGS => self.show_settings(),
            ID_DASHBOARD => {
                let _ = open_url(&self.host.dashboard_url());
            }
            ID_PLANNER => {
                if let Some(url) = self.host.planner_url() {
                    let _ = open_url(&url);
                }
            }
            ID_LOOT_START => self.host.loot_command(LootCommand::Start),
            ID_LOOT_PAUSE => self.host.loot_command(LootCommand::Pause),
            ID_LOOT_STOP => self.host.loot_command(LootCommand::Stop),
            ID_EXIT => self.quit(),
            _ => {}
        }
    }

    fn show_tray_menu(&mut self) {
        unsafe {
            let Ok(menu) = CreatePopupMenu() else {
                return;
            };
            let _ = AppendMenuW(menu, MF_STRING, ID_DASHBOARD, w!("Open dashboard"));
            if self.host.planner_url().is_some() {
                let _ = AppendMenuW(menu, MF_STRING, ID_PLANNER, w!("Open planner"));
            }
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
            let check = if !self.hud.0.is_null() && self.settings.hud {
                MF_CHECKED
            } else {
                MF_UNCHECKED
            };
            let _ = AppendMenuW(menu, MF_STRING | check, ID_SHOW_HUD, w!("Show status HUD"));
            let _ = AppendMenuW(menu, MF_STRING, ID_SETTINGS, w!("Settings…"));
            let loot = self.host.loot_state();
            if loot.enabled() {
                let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
                let start = if loot == crate::LootState::Running {
                    MF_STRING | MF_GRAYED
                } else {
                    MF_STRING
                };
                let pause = if loot == crate::LootState::Stopped {
                    MF_STRING | MF_GRAYED
                } else {
                    MF_STRING
                };
                let stop = if loot == crate::LootState::Stopped {
                    MF_STRING | MF_GRAYED
                } else {
                    MF_STRING
                };
                let _ = AppendMenuW(menu, start, ID_LOOT_START, w!("Start loot capture"));
                let _ = AppendMenuW(
                    menu,
                    pause,
                    ID_LOOT_PAUSE,
                    if loot == crate::LootState::Paused {
                        w!("Resume loot capture")
                    } else {
                        w!("Pause loot capture")
                    },
                );
                let _ = AppendMenuW(menu, stop, ID_LOOT_STOP, w!("Stop loot capture"));
            }
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
            let _ = AppendMenuW(menu, MF_STRING, ID_EXIT, w!("Exit"));
            let mut point = POINT::default();
            if GetCursorPos(&mut point).is_err() {
                let _ = DestroyMenu(menu);
                return;
            }
            let _ = SetForegroundWindow(self.window);
            let command = TrackPopupMenu(
                menu,
                TPM_RETURNCMD | TPM_NONOTIFY,
                point.x,
                point.y,
                None,
                self.window,
                None,
            )
            .0 as usize;
            let _ = PostMessageW(Some(self.window), WM_NULL, WPARAM(0), LPARAM(0));
            let _ = DestroyMenu(menu);
            if command != 0 {
                self.command(command);
            }
        }
    }

    fn handle(
        &mut self,
        hwnd: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> Option<LRESULT> {
        if hwnd == self.window && is_taskbar_created(message, self.taskbar_created) {
            // Explorer restarted and discarded every notification icon. The
            // old registration is gone; re-add ours when it comes back.
            self.tray_added = false;
            if self.options.tray
                && let Err(error) = self.add_tray()
            {
                eprintln!("desktop: could not restore the tray icon: {error}");
            }
            return Some(LRESULT(0));
        }
        match message {
            WM_CLOSE if hwnd == self.window => {
                self.quit();
                Some(LRESULT(0))
            }
            WM_CLOSE if hwnd == self.settings_window => {
                self.hide_settings();
                Some(LRESULT(0))
            }
            WM_TIMER if hwnd == self.window => {
                if self.host.take_show_request() {
                    let _ = open_url(&self.host.dashboard_url());
                }
                if !self.hud.0.is_null() && self.settings.hud && !self.settings_visible() {
                    self.position_hud();
                    unsafe {
                        let _ = InvalidateRect(Some(self.hud), None, false);
                    }
                }
                if self.settings_visible() {
                    self.sync_settings_controls();
                }
                Some(LRESULT(0))
            }
            WM_PAINT if hwnd == self.hud => {
                self.paint_hud();
                Some(LRESULT(0))
            }
            WM_DPICHANGED if hwnd == self.hud && lparam.0 != 0 => {
                let suggested = unsafe { *(lparam.0 as *const RECT) };
                unsafe {
                    let _ = SetWindowPos(
                        self.hud,
                        None,
                        suggested.left,
                        suggested.top,
                        suggested.right - suggested.left,
                        suggested.bottom - suggested.top,
                        SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                }
                self.position_hud();
                unsafe {
                    let _ = InvalidateRect(Some(self.hud), None, false);
                }
                Some(LRESULT(0))
            }
            WM_ERASEBKGND if hwnd == self.hud => Some(LRESULT(1)),
            WM_HOTKEY if hwnd == self.window => {
                match wparam.0 as i32 {
                    HOTKEY_HUD => self.toggle_hud(),
                    HOTKEY_SETTINGS => self.show_settings(),
                    HOTKEY_DASHBOARD => {
                        let _ = open_url(&self.host.dashboard_url());
                    }
                    HOTKEY_QUIT => self.quit(),
                    _ => {}
                }
                Some(LRESULT(0))
            }
            WM_COMMAND if hwnd == self.settings_window => {
                let id = wparam.0 & 0xffff;
                let notification = ((wparam.0 >> 16) & 0xffff) as u16;
                if notification == 0 {
                    self.command(id);
                }
                Some(LRESULT(0))
            }
            WM_TRAY if hwnd == self.window => {
                let event = (lparam.0 & 0xffff) as u32;
                match event {
                    WM_LBUTTONUP => self.toggle_hud(),
                    WM_RBUTTONUP => self.show_tray_menu(),
                    _ => {}
                }
                Some(LRESULT(0))
            }
            _ => None,
        }
    }
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe {
        let pointer = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut Shell;
        if !pointer.is_null() {
            let shell = &mut *pointer;
            if let Some(result) = shell.handle(hwnd, message, wparam, lparam) {
                return result;
            }
        }
        DefWindowProcW(hwnd, message, wparam, lparam)
    }
}

fn hud_rect(anchor: Option<Anchor>, hud: HWND) -> (i32, i32, i32, i32) {
    let dpi = unsafe { GetDpiForWindow(hud) };
    let scale = if dpi == 0 { 1.0 } else { dpi as f32 / 96.0 };
    let width = (HUD_WIDTH as f32 * scale) as i32;
    let height = (HUD_HEIGHT as f32 * scale) as i32;
    if let Some(anchor) = anchor.filter(|anchor| anchor.width > 0 && anchor.height > 0) {
        let x = anchor.x + anchor.width - width - (18.0 * scale) as i32;
        let y = anchor.y + (18.0 * scale) as i32;
        (x, y, width, height)
    } else {
        let screen_width =
            unsafe { GetSystemMetrics(windows::Win32::UI::WindowsAndMessaging::SM_CXSCREEN) };
        (screen_width - width - 24, 24, width, height)
    }
}

fn hud_toggle_target(created: bool, configured: bool) -> bool {
    !created || !configured
}

fn is_taskbar_created(message: u32, registered: u32) -> bool {
    registered != 0 && message == registered
}

unsafe fn draw_text(dc: windows::Win32::Graphics::Gdi::HDC, text: &str, mut rect: RECT) {
    unsafe {
        let mut wide: Vec<u16> = text.encode_utf16().collect();
        let _ = DrawTextW(
            dc,
            &mut wide,
            &mut rect,
            DT_LEFT | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
        );
    }
}

fn set_text(hwnd: HWND, text: &str) {
    let wide: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
    unsafe {
        let _ = SetWindowTextW(hwnd, PCWSTR(wide.as_ptr()));
    }
}

/// A small teal diamond for the notification area. Windows' shared
/// application icon is too generic to distinguish the shell from other tray
/// utilities. If Win32 refuses the custom icon, the caller falls back to the
/// shared icon.
fn make_tray_icon() -> Option<HICON> {
    const SIZE: usize = 16;
    let mut color = vec![0u8; SIZE * SIZE * 3];
    let mut mask = [0xffu8; SIZE * SIZE / 8];
    for y in 0..SIZE {
        for x in 0..SIZE {
            let dx = (x as i32 - 7).abs();
            let dy = (y as i32 - 7).abs();
            if dx + dy <= 6 {
                let offset = (y * SIZE + x) * 3;
                color[offset] = 180;
                color[offset + 1] = 200;
                color[offset + 2] = 70;
                mask[y * 2 + x / 8] &= !(0x80 >> (x % 8));
            }
        }
    }
    unsafe {
        CreateIcon(
            None,
            SIZE as i32,
            SIZE as i32,
            1,
            24,
            mask.as_ptr(),
            color.as_ptr(),
        )
        .ok()
    }
}

fn copy_wide<const N: usize>(target: &mut [u16; N], text: &str) {
    for (slot, value) in target.iter_mut().zip(text.encode_utf16()) {
        *slot = value;
    }
}

fn open_url(url: &str) -> std::io::Result<()> {
    std::process::Command::new("cmd")
        .args(["/C", "start", "", url])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::hud_toggle_target;

    #[test]
    fn a_missing_hud_is_created_on_the_first_toggle() {
        assert!(hud_toggle_target(false, true));
        assert!(hud_toggle_target(false, false));
    }

    #[test]
    fn an_existing_hud_toggles_its_configured_state() {
        assert!(!hud_toggle_target(true, true));
        assert!(hud_toggle_target(true, false));
    }

    #[test]
    fn taskbar_recovery_is_limited_to_the_shell_window_message() {
        use super::is_taskbar_created;
        assert!(is_taskbar_created(0x8000, 0x8000));
        assert!(!is_taskbar_created(0x8000, 0));
        assert!(!is_taskbar_created(0x8001, 0x8000));
    }
}

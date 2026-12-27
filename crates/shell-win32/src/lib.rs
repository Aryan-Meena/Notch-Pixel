use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::path::Path;
use std::ptr;

use core_state::{Action, IslandMode, NotchState};
use windows_sys::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, SIZE, TRUE, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BLENDFUNCTION, CreateCompatibleDC,
    CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, HBITMAP, HDC, HGDIOBJ, SelectObject,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows_sys::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    KEYEVENTF_KEYUP, MOD_ALT, MOD_NOREPEAT, RegisterHotKey, TME_LEAVE, TRACKMOUSEEVENT,
    TrackMouseEvent, UnregisterHotKey, VK_MEDIA_NEXT_TRACK, VK_MEDIA_PLAY_PAUSE,
    VK_MEDIA_PREV_TRACK, VK_VOLUME_DOWN, VK_VOLUME_UP, keybd_event,
};
use windows_sys::Win32::UI::Shell::{
    DragAcceptFiles, DragFinish, DragQueryFileW, HDROP, QUNS_BUSY, QUNS_PRESENTATION_MODE,
    QUNS_RUNNING_D3D_FULL_SCREEN, QUERY_USER_NOTIFICATION_STATE, SHQueryUserNotificationState,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CREATESTRUCTW, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GWLP_USERDATA,
    GetMessageW, GetSystemMetrics, GetWindowLongPtrW, IDC_ARROW, KillTimer, LoadCursorW, MSG,
    PostQuitMessage, RegisterClassExW, SM_CXSCREEN, SW_HIDE, SW_SHOWNOACTIVATE, SetTimer,
    SetWindowLongPtrW, ShowWindow, TranslateMessage, ULW_ALPHA, UpdateLayeredWindow, WM_CREATE,
    WM_DESTROY, WM_DROPFILES, WM_HOTKEY, WM_LBUTTONDOWN, WM_MOUSEMOVE, WM_RBUTTONDOWN, WM_TIMER,
    WNDCLASSEXW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

const WM_MOUSELEAVE: u32 = 0x02A3;
const ANIM_TIMER_ID: usize = 1;
const STATUS_TIMER_ID: usize = 2;
const HOTKEY_TOGGLE_ID: i32 = 1;

struct LayeredSurface {
    hdc: HDC,
    bitmap: HBITMAP,
    old_obj: HGDIOBJ,
    bits: *mut u8,
    width: i32,
    height: i32,
}

impl LayeredSurface {
    unsafe fn new(width: i32, height: i32) -> Self {
        let hdc = CreateCompatibleDC(ptr::null_mut());
        let mut bmi: BITMAPINFO = zeroed();
        bmi.bmiHeader.biSize = size_of::<windows_sys::Win32::Graphics::Gdi::BITMAPINFOHEADER>() as u32;
        bmi.bmiHeader.biWidth = width;
        bmi.bmiHeader.biHeight = -height; // Top-down DIB
        bmi.bmiHeader.biPlanes = 1;
        bmi.bmiHeader.biBitCount = 32;
        bmi.bmiHeader.biCompression = BI_RGB;

        let mut bits: *mut c_void = ptr::null_mut();
        let bitmap = CreateDIBSection(hdc, &bmi, DIB_RGB_COLORS, &mut bits, ptr::null_mut(), 0);
        let old_obj = SelectObject(hdc, bitmap as HGDIOBJ);
        Self { hdc, bitmap, old_obj, bits: bits as *mut u8, width, height }
    }

    unsafe fn present(&mut self, hwnd: HWND, state: &NotchState, win_x: i32) {
        let len = (self.width * self.height * 4) as usize;
        let slice = std::slice::from_raw_parts_mut(self.bits, len);
        render_dcomp::render_frame(state, slice, self.width, self.height);

        let pt_dst = POINT { x: win_x, y: 0 };
        let pt_src = POINT { x: 0, y: 0 };
        let size = SIZE { cx: self.width, cy: self.height };
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        UpdateLayeredWindow(
            hwnd,
            ptr::null_mut(),
            &pt_dst,
            &size,
            self.hdc,
            &pt_src,
            COLORREF::default(),
            &blend,
            ULW_ALPHA,
        );
    }
}

impl Drop for LayeredSurface {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.hdc, self.old_obj);
            DeleteObject(self.bitmap as HGDIOBJ);
            DeleteDC(self.hdc);
        }
    }
}

struct WindowHost {
    state: NotchState,
    surface: LayeredSurface,
    win_x: i32,
    animating: bool,
    tracking_mouse: bool,
    hidden_for_fullscreen: bool,
}

impl WindowHost {
    unsafe fn start_animation(&mut self, hwnd: HWND) {
        if !self.animating {
            SetTimer(hwnd, ANIM_TIMER_ID, 16, None);
            self.animating = true;
        }
    }

    unsafe fn stop_animation(&mut self, hwnd: HWND) {
        if self.animating {
            KillTimer(hwnd, ANIM_TIMER_ID);
            self.animating = false;
        }
    }

    unsafe fn redraw(&mut self, hwnd: HWND) {
        self.surface.present(hwnd, &self.state, self.win_x);
    }

    unsafe fn sync_system_status(&mut self, hwnd: HWND) {
        let mut power: SYSTEM_POWER_STATUS = zeroed();
        if GetSystemPowerStatus(&mut power) != 0 && power.BatteryLifePercent <= 100 {
            self.state.battery_pct = power.BatteryLifePercent;
            self.state.is_charging = power.ACLineStatus == 1;
        }

        let mut quns: QUERY_USER_NOTIFICATION_STATE = 0;
        let is_fullscreen = SHQueryUserNotificationState(&mut quns) == 0
            && matches!(quns, QUNS_BUSY | QUNS_RUNNING_D3D_FULL_SCREEN | QUNS_PRESENTATION_MODE);

        if is_fullscreen != self.hidden_for_fullscreen {
            self.hidden_for_fullscreen = is_fullscreen;
            ShowWindow(hwnd, if is_fullscreen { SW_HIDE } else { SW_SHOWNOACTIVATE });
        }

        if !self.hidden_for_fullscreen {
            self.redraw(hwnd);
        }
    }
}

fn send_vk(vk: u16) {
    unsafe {
        keybd_event(vk as u8, 0, 0, 0);
        keybd_event(vk as u8, 0, KEYEVENTF_KEYUP, 0);
    }
}

fn wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn run(initial_state: NotchState) {
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let hinstance = GetModuleHandleW(ptr::null());
        let class_name = wide_null("NotchPixelNativeClass");

        let mut wc: WNDCLASSEXW = zeroed();
        wc.cbSize = size_of::<WNDCLASSEXW>() as u32;
        wc.lpfnWndProc = Some(wnd_proc);
        wc.hInstance = hinstance;
        wc.hCursor = LoadCursorW(ptr::null_mut(), IDC_ARROW);
        wc.lpszClassName = class_name.as_ptr();
        RegisterClassExW(&wc);

        let (cw, ch) = initial_state.canvas_size();
        let win_x = (GetSystemMetrics(SM_CXSCREEN) - cw).max(0) / 2;

        let host = Box::new(WindowHost {
            state: initial_state,
            surface: LayeredSurface::new(cw, ch),
            win_x,
            animating: false,
            tracking_mouse: false,
            hidden_for_fullscreen: false,
        });

        let ex_style = WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED;
        let hwnd = CreateWindowExW(
            ex_style,
            class_name.as_ptr(),
            wide_null("NotchPixel").as_ptr(),
            WS_POPUP,
            win_x,
            0,
            cw,
            ch,
            ptr::null_mut(),
            ptr::null_mut(),
            hinstance,
            Box::into_raw(host) as *const c_void,
        );

        if hwnd.is_null() {
            return;
        }

        DragAcceptFiles(hwnd, TRUE);
        RegisterHotKey(hwnd, HOTKEY_TOGGLE_ID, MOD_ALT | MOD_NOREPEAT, b'N' as u32);
        SetTimer(hwnd, STATUS_TIMER_ID, 5_000, None);
        ShowWindow(hwnd, SW_SHOWNOACTIVATE);

        let mut msg: MSG = zeroed();
        while GetMessageW(&mut msg, ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_CREATE {
        let cs = &*(lparam as *const CREATESTRUCTW);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize);
        if let Some(host) = (cs.lpCreateParams as *mut WindowHost).as_mut() {
            host.sync_system_status(hwnd);
        }
        return 0;
    }

    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut WindowHost;
    let Some(host) = ptr.as_mut() else {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    };

    match msg {
        WM_MOUSEMOVE => {
            if !host.tracking_mouse {
                let mut tme: TRACKMOUSEEVENT = zeroed();
                tme.cbSize = size_of::<TRACKMOUSEEVENT>() as u32;
                tme.dwFlags = TME_LEAVE;
                tme.hwndTrack = hwnd;
                TrackMouseEvent(&mut tme);
                host.tracking_mouse = true;
            }
            if host.state.mode != IslandMode::Expanded {
                host.state.mode = IslandMode::Expanded;
                host.start_animation(hwnd);
            }
            let x = (lparam & 0xFFFF) as i16 as i32;
            let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
            let hovered = host.state.hit_test_button(x, y);
            if hovered != host.state.hovered_action {
                host.state.hovered_action = hovered;
                host.redraw(hwnd);
            }
            0
        }
        WM_MOUSELEAVE => {
            host.tracking_mouse = false;
            host.state.hovered_action = None;
            host.state.mode = IslandMode::Collapsed;
            host.start_animation(hwnd);
            0
        }
        WM_LBUTTONDOWN => {
            let x = (lparam & 0xFFFF) as i16 as i32;
            let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
            match host.state.hit_test_button(x, y) {
                Some(Action::MediaPrev) => {
                    send_vk(VK_MEDIA_PREV_TRACK);
                    host.state.show_notice("PREV TRACK", 50);
                }
                Some(Action::MediaPlayPause) => {
                    send_vk(VK_MEDIA_PLAY_PAUSE);
                    host.state.show_notice("PLAY / PAUSE", 50);
                }
                Some(Action::MediaNext) => {
                    send_vk(VK_MEDIA_NEXT_TRACK);
                    host.state.show_notice("NEXT TRACK", 50);
                }
                Some(Action::VolDown) => {
                    send_vk(VK_VOLUME_DOWN);
                    host.state.show_notice("VOLUME DOWN", 40);
                }
                Some(Action::VolUp) => {
                    send_vk(VK_VOLUME_UP);
                    host.state.show_notice("VOLUME UP", 40);
                }
                Some(Action::ClearShelf) => {
                    host.state.shelf.clear();
                    host.state.show_notice("SHELF CLEARED", 50);
                }
                Some(Action::Quit) => {
                    DestroyWindow(hwnd);
                    return 0;
                }
                None => {
                    host.state.mode = if host.state.mode == IslandMode::Expanded {
                        IslandMode::Collapsed
                    } else {
                        IslandMode::Expanded
                    };
                }
            }
            host.start_animation(hwnd);
            host.redraw(hwnd);
            0
        }
        WM_RBUTTONDOWN => {
            DestroyWindow(hwnd);
            0
        }
        WM_HOTKEY if wparam as i32 == HOTKEY_TOGGLE_ID => {
            host.state.mode = if host.state.mode == IslandMode::Expanded {
                IslandMode::Collapsed
            } else {
                IslandMode::Expanded
            };
            host.start_animation(hwnd);
            0
        }
        WM_DROPFILES => {
            let hdrop = wparam as HDROP;
            let count = DragQueryFileW(hdrop, 0xFFFF_FFFF, ptr::null_mut(), 0);
            let mut buf = [0u16; 260];
            for i in 0..count {
                let len = DragQueryFileW(hdrop, i, buf.as_mut_ptr(), buf.len() as u32) as usize;
                if len > 0 {
                    let full = String::from_utf16_lossy(&buf[..len]);
                    let name = Path::new(&full)
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or(&full)
                        .to_string();
                    host.state.push_shelf_file(name);
                }
            }
            DragFinish(hdrop);
            host.start_animation(hwnd);
            host.redraw(hwnd);
            0
        }
        WM_TIMER => {
            match wparam {
                ANIM_TIMER_ID => {
                    let keep_going = host.state.tick(1.0 / 60.0);
                    host.redraw(hwnd);
                    if !keep_going {
                        host.stop_animation(hwnd);
                    }
                }
                STATUS_TIMER_ID => host.sync_system_status(hwnd),
                _ => {}
            }
            0
        }
        WM_DESTROY => {
            host.stop_animation(hwnd);
            KillTimer(hwnd, STATUS_TIMER_ID);
            UnregisterHotKey(hwnd, HOTKEY_TOGGLE_ID);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            drop(Box::from_raw(ptr));
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
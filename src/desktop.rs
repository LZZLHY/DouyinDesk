//! Desktop-only integration. A real WebView2 accelerator event is required for
//! browser-focused download shortcuts; a page message cannot emulate it.
use crate::AppEvent;
use gpui_kit::Window;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use smol::channel::Sender;
use webview2_com::{
    AcceleratorKeyPressedEventHandler,
    Microsoft::Web::WebView2::Win32::{
        COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN, COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN,
        COREWEBVIEW2_PHYSICAL_KEY_STATUS,
    },
};
use windows::{
    core::{w, PCWSTR},
    Win32::{
        Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM},
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Input::KeyboardAndMouse::{GetKeyState, VK_CONTROL, VK_MENU, VK_SHIFT},
            Shell::{
                DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass, Shell_NotifyIconW,
                NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_INFO, NIM_ADD, NIM_DELETE,
                NIM_MODIFY, NIN_BALLOONUSERCLICK, NOTIFYICONDATAW,
            },
            WindowsAndMessaging::{
                LoadIconW, RegisterWindowMessageW, SetForegroundWindow, ShowWindow,
                IDI_APPLICATION, SIZE_MINIMIZED, SW_HIDE, SW_RESTORE, WM_APP, WM_LBUTTONUP,
                WM_NCDESTROY, WM_RBUTTONUP, WM_SIZE,
            },
        },
    },
};
use wry::WebViewExtWindows;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shortcut {
    Address,
    Download,
    Quality,
    Downloads,
    Settings,
    Refresh,
    Back,
    Forward,
}
pub fn shortcut(key: &str, ctrl: bool, shift: bool, alt: bool) -> Option<Shortcut> {
    use Shortcut::*;
    match (key, ctrl, shift, alt) {
        ("l", true, false, false) => Some(Address),
        ("d", true, false, false) => Some(Download),
        ("d", true, true, false) => Some(Quality),
        ("j", true, false, false) => Some(Downloads),
        (",", true, false, false) => Some(Settings),
        ("r", true, false, false) => Some(Refresh),
        ("left", false, false, true) => Some(Back),
        ("right", false, false, true) => Some(Forward),
        _ => None,
    }
}
pub fn accelerators(view: &wry::WebView, tx: Sender<AppEvent>) -> windows::core::Result<()> {
    let handler = AcceleratorKeyPressedEventHandler::create(Box::new(move |_, args| {
        let Some(args) = args else {
            return Ok(());
        };
        // SAFETY: WebView2 owns the event arguments on this UI thread. Never
        // reenter the controller from its synchronous accelerator callback.
        unsafe {
            let mut kind = Default::default();
            args.KeyEventKind(&mut kind)?;
            if !matches!(
                kind,
                COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN | COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN
            ) {
                return Ok(());
            }
            let mut key = 0;
            args.VirtualKey(&mut key)?;
            let name = match key {
                0x4c => "l",
                0x44 => "d",
                0x4a => "j",
                0xbc => ",",
                0x52 => "r",
                0x25 => "left",
                0x27 => "right",
                _ => return Ok(()),
            };
            let Some(key) = shortcut(
                name,
                GetKeyState(VK_CONTROL.0 as i32) < 0,
                GetKeyState(VK_SHIFT.0 as i32) < 0,
                GetKeyState(VK_MENU.0 as i32) < 0,
            ) else {
                return Ok(());
            };
            let mut status = COREWEBVIEW2_PHYSICAL_KEY_STATUS::default();
            args.PhysicalKeyStatus(&mut status)?;
            args.SetHandled(true)?;
            if !status.WasKeyDown.as_bool() {
                let _ = tx.try_send(AppEvent::Accelerator(key));
            }
        }
        Ok(())
    }));
    let mut token = 0;
    // SAFETY: the controller holds the handler until this WebView is destroyed.
    unsafe {
        view.controller()
            .add_AcceleratorKeyPressed(&handler, &mut token)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BrowserFault {
    Browser,
    Renderer,
    Gpu,
    Hung,
}
impl BrowserFault {
    pub fn label(self) -> &'static str {
        match self {
            Self::Browser => "浏览器进程退出",
            Self::Renderer => "页面渲染进程退出",
            Self::Gpu => "图形进程退出",
            Self::Hung => "页面响应过慢",
        }
    }
    pub fn page_lost(self) -> bool {
        matches!(self, Self::Browser | Self::Renderer)
    }
}
pub fn watch_browser(
    view: &wry::WebView,
    tx: Sender<AppEvent>,
    instance: usize,
) -> windows::core::Result<()> {
    use webview2_com::{
        Microsoft::Web::WebView2::Win32::{
            COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED as BROWSER,
            COREWEBVIEW2_PROCESS_FAILED_KIND_GPU_PROCESS_EXITED as GPU,
            COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED as RENDERER,
            COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_UNRESPONSIVE as HUNG,
        },
        ProcessFailedEventHandler,
    };
    let handler = ProcessFailedEventHandler::create(Box::new(move |_, args| {
        if let Some(args) = args {
            let mut kind = Default::default();
            // SAFETY: the event owns its arguments during this callback.
            unsafe {
                args.ProcessFailedKind(&mut kind)?;
            }
            let fault = match kind {
                BROWSER => BrowserFault::Browser,
                RENDERER => BrowserFault::Renderer,
                GPU => BrowserFault::Gpu,
                HUNG => BrowserFault::Hung,
                _ => return Ok(()),
            };
            let _ = tx.try_send(AppEvent::BrowserFault(instance, fault));
        }
        Ok(())
    }));
    // SAFETY: WebView2 retains the callback for this controller's lifetime.
    // The callback only posts an enum. Never destroy or reload from the COM event.
    let mut token = 0;
    unsafe {
        view.controller()
            .CoreWebView2()?
            .add_ProcessFailed(&handler, &mut token)
    }
}

const TRAY: u32 = WM_APP + 0x43a;
const SUBCLASS: usize = 0x44445901;
fn icon(hwnd: HWND) -> NOTIFYICONDATAW {
    // SAFETY: LoadIcon returns shared module or system icons, not owned by us.
    let h_icon = unsafe {
        GetModuleHandleW(None)
            .and_then(|h| {
                LoadIconW(
                    Some(HINSTANCE(h.0)),
                    PCWSTR(std::ptr::without_provenance(1)),
                )
            })
            .or_else(|_| LoadIconW(None, IDI_APPLICATION))
            .unwrap_or_default()
    };
    let mut item = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: 1,
        uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
        uCallbackMessage: TRAY,
        hIcon: h_icon,
        ..Default::default()
    };
    put(&mut item.szTip, "DouyinDesk · 点击打开下载器");
    item
}
fn put(dst: &mut [u16], text: &str) {
    let mut offset = 0;
    for ch in text.chars() {
        if offset + ch.len_utf16() >= dst.len() {
            break;
        }
        offset += ch.encode_utf16(&mut dst[offset..]).len();
    }
}
fn restore(hwnd: HWND) {
    // SAFETY: called only from the registered owner window callback.
    unsafe {
        let _ = ShowWindow(hwnd, SW_RESTORE);
        let _ = SetForegroundWindow(hwnd);
    }
}
unsafe extern "system" fn callback(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _id: usize,
    flags: usize,
) -> LRESULT {
    // SAFETY: this handler uses no borrowed Rust state. Flags are plain
    // integers, so synchronous nested window messages cannot alias a borrow.
    unsafe {
        if msg == TRAY
            && matches!(
                lp.0 as u32,
                WM_LBUTTONUP | WM_RBUTTONUP | NIN_BALLOONUSERCLICK
            )
        {
            restore(hwnd);
            return LRESULT(0);
        }
        if msg == WM_SIZE && wp.0 == SIZE_MINIMIZED as usize && flags & 1 != 0 {
            // Only hide when the tray icon is still reachable.
            if Shell_NotifyIconW(NIM_MODIFY, &icon(hwnd)).as_bool() {
                let _ = ShowWindow(hwnd, SW_HIDE);
            }
        }
        if flags >> 1 != 0
            && msg == (flags >> 1) as u32
            && !Shell_NotifyIconW(NIM_ADD, &icon(hwnd)).as_bool()
        {
            restore(hwnd);
        }
        if msg == WM_NCDESTROY {
            let _ = Shell_NotifyIconW(NIM_DELETE, &icon(hwnd));
            let _ = RemoveWindowSubclass(hwnd, Some(callback), SUBCLASS);
        }
        DefSubclassProc(hwnd, msg, wp, lp)
    }
}
#[derive(Default)]
pub struct Tray {
    owner: Option<isize>,
    installed: bool,
}
impl Tray {
    pub fn new(window: &Window) -> Self {
        Self {
            owner: HasWindowHandle::window_handle(window)
                .ok()
                .and_then(|w| match w.as_raw() {
                    RawWindowHandle::Win32(h) => Some(h.hwnd.get()),
                    _ => None,
                }),
            installed: false,
        }
    }
    pub fn configure(&mut self, enabled: bool, notify: bool) -> bool {
        if !enabled && !notify {
            self.remove();
            return true;
        }
        let Some(owner) = self.owner else {
            return false;
        };
        let hwnd = HWND(owner as *mut _);
        // SAFETY: called on the GPUI owner thread during this window's life.
        unsafe {
            let created = RegisterWindowMessageW(w!("TaskbarCreated"));
            let flags = ((created as usize) << 1) | usize::from(enabled);
            if !SetWindowSubclass(hwnd, Some(callback), SUBCLASS, flags).as_bool() {
                return false;
            }
            if !self.installed && !Shell_NotifyIconW(NIM_ADD, &icon(hwnd)).as_bool() {
                let _ = RemoveWindowSubclass(hwnd, Some(callback), SUBCLASS);
                return false;
            }
        }
        self.installed = true;
        true
    }
    pub fn notify(&self, success: bool) {
        if !self.installed {
            return;
        }
        let Some(owner) = self.owner else {
            return;
        };
        let mut data = icon(HWND(owner as *mut _));
        data.uFlags = NIF_INFO;
        data.dwInfoFlags = NIIF_INFO;
        put(
            &mut data.szInfoTitle,
            if success {
                "DouyinDesk · 已保存"
            } else {
                "DouyinDesk · 下载未完成"
            },
        );
        put(
            &mut data.szInfo,
            if success {
                "作品已保存到所选目录。"
            } else {
                "请在下载列表中查看原因并重试。"
            },
        );
        // SAFETY: Windows copies the structure before returning.
        unsafe {
            let _ = Shell_NotifyIconW(NIM_MODIFY, &data);
        }
    }
    fn remove(&mut self) {
        if !self.installed {
            return;
        }
        if let Some(owner) = self.owner {
            let hwnd = HWND(owner as *mut _);
            // SAFETY: cleanup of the icon and callback for the same owner.
            unsafe {
                let _ = Shell_NotifyIconW(NIM_DELETE, &icon(hwnd));
                let _ = RemoveWindowSubclass(hwnd, Some(callback), SUBCLASS);
            }
        }
        self.installed = false;
    }
}
impl Drop for Tray {
    fn drop(&mut self) {
        self.remove();
    }
}
/// Style only our own title bar. Older Windows versions ignore unsupported attributes.
pub fn caption(window: &Window, light: bool) {
    use windows::Win32::Graphics::Dwm::{
        DwmSetWindowAttribute, DWMWA_CAPTION_COLOR, DWMWA_TEXT_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE,
    };
    let Ok(handle) = HasWindowHandle::window_handle(window) else {
        return;
    };
    let RawWindowHandle::Win32(handle) = handle.as_raw() else {
        return;
    };
    let hwnd = HWND(handle.hwnd.get() as *mut _);
    // COLORREF uses BBGGRR. No changes to global Windows appearance.
    for (key, value) in [
        (DWMWA_USE_IMMERSIVE_DARK_MODE, u32::from(!light)),
        (DWMWA_CAPTION_COLOR, if light { 0xfbf9f8 } else { 0x1f1917 }),
        (DWMWA_TEXT_COLOR, if light { 0x291d16 } else { 0xfaf5f3 }),
    ] {
        // SAFETY: the actual window owns the HWND; all three attributes are DWORDs.
        unsafe {
            let _ = DwmSetWindowAttribute(
                hwnd,
                key,
                std::ptr::from_ref(&value).cast(),
                std::mem::size_of::<u32>() as u32,
            );
        }
    }
}

/// Request the browser's lower background memory target if this version
/// supports it. Do not suspend the renderer: batch navigation and verification
/// can still need the DOM, even when native transfers run in the background.
pub fn background(view: &wry::WebView, hidden: bool) {
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2_19, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW,
        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL,
    };
    use windows::core::Interface;
    // SAFETY: obtained and used on the GPUI thread for the active controller.
    unsafe {
        if let Ok(web) = view
            .controller()
            .CoreWebView2()
            .and_then(|v| v.cast::<ICoreWebView2_19>())
        {
            let level = if hidden {
                COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW
            } else {
                COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL
            };
            let _ = web.SetMemoryUsageTargetLevel(level);
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
enum Meter {
    #[default]
    Idle,
    Unknown,
    Running(u64),
    Paused,
}
impl From<crate::queue::Summary> for Meter {
    fn from(s: crate::queue::Summary) -> Self {
        if s.running > 0 {
            return s
                .fraction()
                .map(|f| Meter::Running((f * 100.).round() as u64))
                .unwrap_or(Meter::Unknown);
        }
        if s.waiting > 0 {
            Meter::Unknown
        } else if s.paused > 0 {
            Meter::Paused
        } else {
            Meter::Idle
        }
    }
}
#[derive(Default)]
pub struct Taskbar {
    client: Option<windows::Win32::UI::Shell::ITaskbarList3>,
    last: Meter,
}
impl Taskbar {
    pub fn update(&mut self, window: &Window, summary: crate::queue::Summary) {
        use windows::Win32::{
            System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER},
            UI::Shell::{
                ITaskbarList3, TaskbarList, TBPF_INDETERMINATE, TBPF_NOPROGRESS, TBPF_NORMAL,
                TBPF_PAUSED,
            },
        };
        let next = Meter::from(summary);
        if self.last == next {
            return;
        }
        let Ok(handle) = HasWindowHandle::window_handle(window) else {
            return;
        };
        let RawWindowHandle::Win32(h) = handle.as_raw() else {
            return;
        };
        let hwnd = HWND(h.hwnd.get() as *mut _);
        // SAFETY: taskbar COM objects never leave this UI apartment. A missing
        // Explorer shell is nonfatal and does not affect the job itself.
        unsafe {
            if self.client.is_none() {
                if let Ok(client) =
                    CoCreateInstance::<_, ITaskbarList3>(&TaskbarList, None, CLSCTX_INPROC_SERVER)
                {
                    if client.HrInit().is_ok() {
                        self.client = Some(client);
                    }
                }
            }
            self.last = next;
            let Some(client) = self.client.as_ref() else {
                return;
            };
            let result = match next {
                Meter::Idle => client.SetProgressState(hwnd, TBPF_NOPROGRESS),
                Meter::Unknown => client.SetProgressState(hwnd, TBPF_INDETERMINATE),
                Meter::Paused => client.SetProgressState(hwnd, TBPF_PAUSED),
                Meter::Running(n) => client
                    .SetProgressState(hwnd, TBPF_NORMAL)
                    .and_then(|()| client.SetProgressValue(hwnd, n, 100)),
            };
            if result.is_err() {
                self.client = None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_lost_top_level_processes_discard_the_surface() {
        assert!(BrowserFault::Browser.page_lost());
        assert!(BrowserFault::Renderer.page_lost());
        assert!(!BrowserFault::Gpu.page_lost());
        assert!(!BrowserFault::Hung.page_lost());
    }
    #[test]
    fn key_bindings_are_exact() {
        assert_eq!(shortcut("d", true, true, false), Some(Shortcut::Quality));
        assert_eq!(shortcut("d", true, false, false), Some(Shortcut::Download));
        assert_eq!(shortcut("d", false, false, false), None);
        assert_eq!(shortcut("d", true, false, true), None);
        let mut dst = [0u16; 3];
        put(&mut dst, "😀A");
        assert_eq!(dst[2], 0);
    }
}

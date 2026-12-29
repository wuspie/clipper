//! Small requests to Windows.
use std::path::Path;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{FILETIME, POINT, RECT, SYSTEMTIME};
use windows_sys::Win32::Graphics::Gdi::{
    DEVMODEW, DISPLAY_DEVICE_ATTACHED_TO_DESKTOP, DISPLAY_DEVICE_PRIMARY_DEVICE, DISPLAY_DEVICEW, ENUM_CURRENT_SETTINGS, EnumDisplayDevicesW, EnumDisplaySettingsW,
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFOEXW, MonitorFromPoint, MonitorFromWindow,
};
use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
use windows_sys::Win32::System::Registry::*;
use windows_sys::Win32::System::SystemInformation::GetLocalTime;
use windows_sys::Win32::System::Threading::GetCurrentProcess;
use windows_sys::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
use windows_sys::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
use windows_sys::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData};
use windows_sys::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CONTROL, VK_SHIFT};
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, EDD_GET_DEVICE_INTERFACE_NAME, GetForegroundWindow, IsWindow, PM_QS_POSTMESSAGE, PM_REMOVE, PeekMessageW, SW_SHOWNORMAL, SetForegroundWindow,
};

use crate::detect::{from_wide, is_elevated, monitor_rect, rect_of, registry_string, wide};

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

pub fn autostart() -> bool {
    let exe = std::env::current_exe().unwrap_or_default().to_string_lossy().to_lowercase();
    registry_string(HKEY_CURRENT_USER, RUN, "Clipper").is_some_and(|v| v.to_lowercase().contains(&exe))
}

pub fn set_autostart(on: bool) -> Result<(), String> {
    let (key, name) = (wide(RUN), wide("Clipper"));
    let code = if on {
        let value = wide(&format!("\"{}\" --background", std::env::current_exe().map_err(|e| e.to_string())?.display()));
        unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), REG_SZ, value.as_ptr().cast(), value.len() as u32 * 2) }
    } else {
        unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr()) }
    };
    if code == 0 { Ok(()) } else { Err(crate::text::autostart_not_set(code)) }
}

/// A screen of the desktop.
#[derive(Clone, Debug, PartialEq)]
pub struct Screen {
    /// As the recorder tells screens apart.
    pub id: String,
    pub main: bool,
    /// In physical pixels, as it is turned.
    pub size: (u32, u32),
}

/// The video output number `i`, or the screen number `i` of the output named `of`.
unsafe fn display(of: *const u16, i: u32, flags: u32) -> Option<DISPLAY_DEVICEW> {
    unsafe {
        let mut d: DISPLAY_DEVICEW = std::mem::zeroed();
        d.cb = size_of::<DISPLAY_DEVICEW>() as u32;
        (EnumDisplayDevicesW(of, i, &mut d, flags) != 0).then_some(d)
    }
}

/// The `Screen::id` of what is connected to the output `name`.
unsafe fn screen_id(name: &[u16; 32]) -> String {
    unsafe { display(name.as_ptr(), 0, EDD_GET_DEVICE_INTERFACE_NAME) }.map_or_else(|| from_wide(name), |m| from_wide(&m.DeviceID))
}

/// The `Screen::id` of the screen that most of a window is on.
pub fn screen_of(window: isize) -> Option<String> {
    unsafe {
        let mut m: MONITORINFOEXW = std::mem::zeroed();
        m.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        let monitor = MonitorFromWindow(window as _, MONITOR_DEFAULTTONEAREST);
        (GetMonitorInfoW(monitor, (&raw mut m).cast()) != 0).then(|| screen_id(&m.szDevice))
    }
}

/// The screens there are at the moment. Asked of their modes, as the bounds of a monitor are scaled
/// for a program that has not said yet that it knows about scale.
pub fn screens() -> Vec<Screen> {
    unsafe {
        let outputs = (0..).map_while(|i| display(null(), i, 0)).filter(|d| d.StateFlags & DISPLAY_DEVICE_ATTACHED_TO_DESKTOP != 0);
        outputs
            .filter_map(|d| {
                let name = d.DeviceName.as_ptr();
                let mut mode: DEVMODEW = std::mem::zeroed();
                mode.dmSize = size_of::<DEVMODEW>() as u16;
                if EnumDisplaySettingsW(name, ENUM_CURRENT_SETTINGS, &mut mode) == 0 {
                    return None;
                }
                Some(Screen { id: screen_id(&d.DeviceName), main: d.StateFlags & DISPLAY_DEVICE_PRIMARY_DEVICE != 0, size: (mode.dmPelsWidth, mode.dmPelsHeight) })
            })
            .collect()
    }
}

/// Free space on the disk of `path`, which need not exist yet.
pub fn free_bytes(path: &Path) -> Option<u64> {
    let there = path.ancestors().find(|p| p.is_dir())?;
    let mut free = 0;
    let ok = unsafe { GetDiskFreeSpaceExW(wide(&there.to_string_lossy()).as_ptr(), &mut free, null_mut(), null_mut()) };
    (ok != 0).then_some(free)
}

/// Opens a file or folder in its program; `runas` starts one with an administrator's rights.
pub fn open(path: &Path, verb: &str, args: &str) -> bool {
    let (path, verb, args) = (wide(&path.to_string_lossy()), wide(verb), wide(args));
    unsafe { ShellExecuteW(null_mut(), verb.as_ptr(), path.as_ptr(), args.as_ptr(), null(), SW_SHOWNORMAL) as isize > 32 }
}

/// Shows the recycle bin of Windows.
pub fn open_bin() {
    let _ = std::process::Command::new("explorer.exe").arg("shell:RecycleBinFolder").spawn();
}

pub fn show_in_folder(path: &Path) {
    use std::os::windows::process::CommandExt;
    let _ = std::process::Command::new("explorer.exe").raw_arg(format!("/select,\"{}\"", path.display())).spawn();
}

/// Moves a file to the recycle bin. Where there is none, Windows asks before it deletes for good.
pub fn recycle(path: &Path) -> bool {
    let mut from = wide(&path.to_string_lossy());
    // A list of paths, which ends with an empty one.
    from.push(0);
    let flags = FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_WANTNUKEWARNING | FOF_NOERRORUI | FOF_SILENT;
    let mut op = SHFILEOPSTRUCTW {
        hwnd: null_mut(),
        wFunc: FO_DELETE,
        pFrom: from.as_ptr(),
        pTo: null(),
        fFlags: flags as u16,
        fAnyOperationsAborted: 0,
        hNameMappings: null_mut(),
        lpszProgressTitle: null(),
    };
    unsafe {
        let com = CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32) >= 0;
        let done = SHFileOperationW(&mut op) == 0 && op.fAnyOperationsAborted == 0;
        if com {
            CoUninitialize();
        }
        done
    }
}

/// Puts a file on the clipboard, as Explorer does, to paste into a chat or a folder.
pub fn copy_file(path: &Path) -> bool {
    const FILES: u32 = 15;
    // DROPFILES: where the paths start, a point, two flags, the last one for wide characters.
    let mut data: Vec<u8> = [20u32, 0, 0, 0, 1].iter().flat_map(|v| v.to_le_bytes()).collect();
    data.extend(wide(&path.to_string_lossy()).into_iter().chain([0]).flat_map(u16::to_le_bytes));
    unsafe {
        if OpenClipboard(null_mut()) == 0 {
            return false;
        }
        EmptyClipboard();
        let memory = GlobalAlloc(GMEM_MOVEABLE, data.len());
        let to = GlobalLock(memory).cast::<u8>();
        let mut done = false;
        if !to.is_null() {
            to.copy_from_nonoverlapping(data.as_ptr(), data.len());
            GlobalUnlock(memory);
            // Windows owns the memory from here on.
            done = !SetClipboardData(FILES, memory).is_null();
        }
        CloseClipboard();
        done
    }
}

pub fn elevated() -> bool {
    is_elevated(unsafe { GetCurrentProcess() })
}

/// Whether Ctrl and Shift are held, as of the input being handled. CPUI tells it only to its own
/// tables.
#[cfg_attr(test, expect(dead_code))]
pub fn held() -> (bool, bool) {
    let held = |key: u16| unsafe { GetKeyState(key.into()) } < 0;
    (held(VK_CONTROL), held(VK_SHIFT))
}

pub fn front_window() -> isize {
    unsafe { GetForegroundWindow() as isize }
}

pub fn bring_back(window: isize) {
    unsafe {
        if IsWindow(window as _) != 0 {
            SetForegroundWindow(window as _);
        }
    }
}

/// Lets the windows of this thread go once the app has ended. CPUI closes a window with a message to
/// it, which nobody reads after its loop is over, and the window would stay until the process ends.
pub fn close_windows() {
    unsafe {
        let mut message = std::mem::zeroed();
        // Only what was posted: a window that is not drawn any more asks for it without end.
        while PeekMessageW(&mut message, null_mut(), 0, 0, PM_REMOVE | PM_QS_POSTMESSAGE) != 0 {
            DispatchMessageW(&message);
        }
    }
}

pub fn monitor_of(window: isize) -> [i32; 4] {
    sides(monitor_rect(window as _))
}

/// The screen at a point, or the nearest one.
pub fn monitor_at((x, y): (i32, i32)) -> [i32; 4] {
    sides(rect_of(unsafe { MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST) }))
}

fn sides(r: RECT) -> [i32; 4] {
    [r.left, r.top, r.right - r.left, r.bottom - r.top]
}

pub fn local_time() -> String {
    unsafe {
        let mut t = std::mem::zeroed();
        GetLocalTime(&mut t);
        written(&t)
    }
}

fn written(t: &SYSTEMTIME) -> String {
    format!("{}-{:02}-{:02} {:02}-{:02}-{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond)
}

/// The local time of a moment as files have it, written as that of clips.
pub fn file_time(at: u64) -> String {
    let at = FILETIME { dwLowDateTime: at as u32, dwHighDateTime: (at >> 32) as u32 };
    unsafe {
        let (mut world, mut local) = (std::mem::zeroed(), std::mem::zeroed());
        let known = FileTimeToSystemTime(&at, &mut world) != 0 && SystemTimeToTzSpecificLocalTime(null(), &world, &mut local) != 0;
        if known { written(&local) } else { String::new() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::UI::WindowsAndMessaging::{CreateWindowExW, PostMessageW, WM_CLOSE, WS_POPUP};

    #[test]
    fn a_window_is_on_one_of_the_screens() {
        let on = screen_of(unsafe { windows_sys::Win32::UI::WindowsAndMessaging::GetDesktopWindow() } as isize);
        let screens = screens();
        // A computer without a screen has none for the window either.
        assert!(screens.is_empty() || on.is_some_and(|id| screens.iter().any(|s| s.id == id)));
    }

    #[test]
    fn times_of_files_are_written() {
        // At noon the day is the same nearly everywhere.
        assert!(file_time(133_485_408_000_000_000).starts_with("2024-01-01 "), "{}", file_time(133_485_408_000_000_000));
    }

    #[test]
    fn a_window_told_to_close_is_gone() {
        unsafe {
            let class = wide("STATIC");
            let window = CreateWindowExW(0, class.as_ptr(), null(), WS_POPUP, 0, 0, 9, 9, null_mut(), null_mut(), null_mut(), null());
            assert!(!window.is_null());
            PostMessageW(window, WM_CLOSE, 0, 0);
            assert_ne!(IsWindow(window), 0, "nobody has read it yet");
            close_windows();
            assert_eq!(IsWindow(window), 0);
        }
    }

    #[test]
    fn screens_have_a_size() {
        let all = screens();
        println!("{all:?}");
        assert!(all.iter().all(|s| !s.id.is_empty() && s.size.0 > 0 && s.size.1 > 0));
        assert!(all.iter().filter(|s| s.main).count() <= 1);
    }
}

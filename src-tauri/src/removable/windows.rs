//! Removable drive detection on Windows, ported from Lymic's `removable/windows.rs`: a hidden
//! top-level window receives `WM_DEVICECHANGE`; volumes of drive type `DRIVE_REMOVABLE` are
//! reported with their volume GUID path as id. Mounted volumes are reported once at start.
//! Each Account has its own monitor, whose window and thread end when it is dropped.

#[cfg(target_os = "windows")]
use super::model::{VolumeEvent, VolumeInfo, VolumeRemoval};
#[cfg(target_os = "windows")]
use super::monitor::RemovableMediaMonitor;
#[cfg(target_os = "windows")]
use std::ffi::OsStr;
#[cfg(target_os = "windows")]
use std::os::windows::ffi::OsStrExt;
#[cfg(target_os = "windows")]
use std::sync::{Arc, Mutex, MutexGuard};
#[cfg(target_os = "windows")]
use tokio::sync::mpsc::Sender;
#[cfg(target_os = "windows")]
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
#[cfg(target_os = "windows")]
use windows_sys::Win32::Storage::FileSystem::{
    GetDriveTypeW, GetVolumeInformationW, GetVolumeNameForVolumeMountPointW,
};
#[cfg(target_os = "windows")]
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
#[cfg(target_os = "windows")]
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW, PostMessageW,
    PostQuitMessage, RegisterClassExW, TranslateMessage, MSG, WM_CLOSE, WNDCLASSEXW,
    WS_EX_TOOLWINDOW, WS_POPUP,
};

#[cfg(target_os = "windows")]
pub const DRIVE_REMOVABLE: u32 = 2;
#[cfg(target_os = "windows")]
pub const WM_DEVICECHANGE: u32 = 0x0219;
#[cfg(target_os = "windows")]
pub const DBT_DEVICEARRIVAL: u32 = 0x8000;
#[cfg(target_os = "windows")]
pub const DBT_DEVICEREMOVECOMPLETE: u32 = 0x8004;
#[cfg(target_os = "windows")]
pub const DBT_DEVTYP_VOLUME: u32 = 0x00000002;

#[cfg(target_os = "windows")]
pub fn get_volume_info_for_drive(drive_letter: char) -> Option<VolumeInfo> {
    let root_path = format!("{}:\\", drive_letter.to_ascii_uppercase());
    let wide_root: Vec<u16> = OsStr::new(&root_path)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();

    unsafe {
        let drive_type = GetDriveTypeW(wide_root.as_ptr());
        if drive_type != DRIVE_REMOVABLE {
            return None;
        }

        let mut volume_guid_buf = [0u16; 128];
        if GetVolumeNameForVolumeMountPointW(
            wide_root.as_ptr(),
            volume_guid_buf.as_mut_ptr(),
            volume_guid_buf.len() as u32,
        ) == 0
        {
            return None;
        }

        let volume_guid_len = volume_guid_buf
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(volume_guid_buf.len());
        let volume_guid = String::from_utf16_lossy(&volume_guid_buf[..volume_guid_len]);

        let mut volume_name_buf = [0u16; 260];
        let mut serial_number = 0u32;
        let mut max_component_len = 0u32;
        let mut file_system_flags = 0u32;
        let mut fs_name_buf = [0u16; 260];

        let name_res = GetVolumeInformationW(
            wide_root.as_ptr(),
            volume_name_buf.as_mut_ptr(),
            volume_name_buf.len() as u32,
            &mut serial_number,
            &mut max_component_len,
            &mut file_system_flags,
            fs_name_buf.as_mut_ptr(),
            fs_name_buf.len() as u32,
        );

        let display_name = if name_res != 0 {
            let name_len = volume_name_buf.iter().position(|&c| c == 0).unwrap_or(0);
            let name = String::from_utf16_lossy(&volume_name_buf[..name_len])
                .trim()
                .to_string();
            if name.is_empty() {
                format!("{}:", drive_letter.to_ascii_uppercase())
            } else {
                name
            }
        } else {
            format!("{}:", drive_letter.to_ascii_uppercase())
        };

        Some(VolumeInfo {
            volume_id: volume_guid,
            mount_path: root_path,
            display_name,
        })
    }
}

#[cfg(target_os = "windows")]
pub(crate) fn seed_mounted_removable_volumes<F>(tx: &Sender<VolumeEvent>, mut get_volume_info: F)
where
    F: FnMut(char) -> Option<VolumeInfo>,
{
    for drive_letter in (b'A'..=b'Z').map(char::from) {
        if let Some(volume) = get_volume_info(drive_letter) {
            let _ = tx.blocking_send(VolumeEvent::Arrival(volume));
        }
    }
}

#[cfg(target_os = "windows")]
#[repr(C)]
struct DevBroadcastHdr {
    dbch_size: u32,
    dbch_devicetype: u32,
    dbch_reserved: u32,
}

#[cfg(target_os = "windows")]
#[repr(C)]
struct DevBroadcastVolume {
    dbcv_size: u32,
    dbcv_devicetype: u32,
    dbcv_reserved: u32,
    dbcv_unitmask: u32,
    dbcv_flags: u16,
}

/// The drives a `WM_DEVICECHANGE` structure names, one bit per letter; 0 when it describes no
/// volume or is too short to hold them.
///
/// # Safety
/// `header` must point to a readable structure of at least `dbch_size` bytes that starts with a
/// `DevBroadcastHdr`.
#[cfg(target_os = "windows")]
unsafe fn volume_unitmask(header: *const DevBroadcastHdr) -> u32 {
    /// Up to the end of the last field read here.
    const NEEDED: usize =
        std::mem::offset_of!(DevBroadcastVolume, dbcv_unitmask) + std::mem::size_of::<u32>();
    if (*header).dbch_devicetype != DBT_DEVTYP_VOLUME || ((*header).dbch_size as usize) < NEEDED {
        return 0;
    }
    (*header.cast::<DevBroadcastVolume>()).dbcv_unitmask
}

/// The drive letters set in `unitmask` (bit 0 is `A`).
#[cfg(target_os = "windows")]
fn drive_letters(unitmask: u32) -> impl Iterator<Item = char> {
    ('A'..='Z')
        .enumerate()
        .filter(move |(bit, _)| unitmask & (1 << bit) != 0)
        .map(|(_, letter)| letter)
}

#[cfg(target_os = "windows")]
#[derive(Default)]
pub struct WindowsRemovableMediaMonitor {
    message_loop: Arc<Mutex<MessageLoop>>,
}

/// The thread with the hidden window.
#[cfg(target_os = "windows")]
#[derive(Default)]
enum MessageLoop {
    #[default]
    Idle,
    /// The thread runs but has no window yet.
    Starting,
    /// The handle of its window.
    Running(isize),
    /// The monitor was dropped.
    Stopped,
}

#[cfg(target_os = "windows")]
fn lock(message_loop: &Mutex<MessageLoop>) -> MutexGuard<'_, MessageLoop> {
    message_loop
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[cfg(target_os = "windows")]
impl Drop for WindowsRemovableMediaMonitor {
    fn drop(&mut self) {
        let mut message_loop = lock(&self.message_loop);
        if let MessageLoop::Running(window) = *message_loop {
            // SAFETY: the thread destroys its window only after it left `Running`, under this lock.
            unsafe { PostMessageW(window as HWND, WM_CLOSE, 0, 0) };
        }
        *message_loop = MessageLoop::Stopped;
    }
}

#[cfg(target_os = "windows")]
impl WindowsRemovableMediaMonitor {
    pub fn new() -> Self {
        Self::default()
    }
}

#[cfg(target_os = "windows")]
impl RemovableMediaMonitor for WindowsRemovableMediaMonitor {
    fn start(&self, tx: Sender<VolumeEvent>) -> Result<(), String> {
        {
            let mut message_loop = lock(&self.message_loop);
            if !matches!(*message_loop, MessageLoop::Idle) {
                return Ok(());
            }
            *message_loop = MessageLoop::Starting;
        }
        let message_loop = self.message_loop.clone();

        std::thread::Builder::new()
            .name("paperless-ai-device-monitor".to_string())
            .spawn(move || {
                run_message_loop(tx, &message_loop);
            })
            .map_err(|e| e.to_string())?;

        Ok(())
    }
}

#[cfg(target_os = "windows")]
struct WindowContext {
    tx: Sender<VolumeEvent>,
}

#[cfg(target_os = "windows")]
unsafe extern "system" fn window_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetWindowLongPtrW, SetWindowLongPtrW, CREATESTRUCTW, GWLP_USERDATA,
    };

    if msg == windows_sys::Win32::UI::WindowsAndMessaging::WM_CREATE {
        let createstruct = lparam as *const CREATESTRUCTW;
        if !createstruct.is_null() {
            let user_data = (*createstruct).lpCreateParams;
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, user_data as isize);
        }
        return 0;
    }

    if msg == WM_DEVICECHANGE {
        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut WindowContext;
        if !ptr.is_null() {
            let ctx = &*ptr;
            let event_type = wparam as u32;

            if event_type == DBT_DEVICEARRIVAL && lparam != 0 {
                for drive_letter in drive_letters(volume_unitmask(lparam as *const _)) {
                    if let Some(info) = get_volume_info_for_drive(drive_letter) {
                        let _ = ctx.tx.blocking_send(VolumeEvent::Arrival(info));
                    }
                }
            } else if event_type == DBT_DEVICEREMOVECOMPLETE && lparam != 0 {
                for drive_letter in drive_letters(volume_unitmask(lparam as *const _)) {
                    let drive_str = format!("{}:\\", drive_letter);
                    let _ = ctx
                        .tx
                        .blocking_send(VolumeEvent::Removal(VolumeRemoval::MountPath(drive_str)));
                }
            }
        }
        return 0;
    }

    if msg == WM_CLOSE {
        PostQuitMessage(0);
        return 0;
    }

    DefWindowProcW(hwnd, msg, wparam, lparam)
}

#[cfg(target_os = "windows")]
fn run_message_loop(tx: Sender<VolumeEvent>, message_loop: &Mutex<MessageLoop>) {
    unsafe {
        seed_mounted_removable_volumes(&tx, get_volume_info_for_drive);

        let h_instance = GetModuleHandleW(std::ptr::null());
        let class_name: Vec<u16> = OsStr::new("PaperlessAiDesktopDeviceMonitorWindow")
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();

        let wnd_class = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: 0,
            lpfnWndProc: Some(window_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: h_instance,
            hIcon: std::ptr::null_mut(),
            hCursor: std::ptr::null_mut(),
            hbrBackground: std::ptr::null_mut(),
            lpszMenuName: std::ptr::null(),
            lpszClassName: class_name.as_ptr(),
            hIconSm: std::ptr::null_mut(),
        };

        // Fails when the monitor of another Account has registered the class; it can be used then.
        RegisterClassExW(&wnd_class);

        let mut context = WindowContext { tx };

        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            class_name.as_ptr(),
            std::ptr::null(),
            WS_POPUP,
            0,
            0,
            0,
            0,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            h_instance,
            &mut context as *mut _ as *mut _,
        );

        if hwnd.is_null() {
            leave(message_loop);
            return;
        }

        let stopped = {
            let mut message_loop = lock(message_loop);
            let stopped = matches!(*message_loop, MessageLoop::Stopped);
            if !stopped {
                *message_loop = MessageLoop::Running(hwnd as isize);
            }
            stopped
        };
        if !stopped {
            let mut msg: MSG = std::mem::zeroed();
            // Without a window filter: `WM_QUIT` belongs to the thread, not to the window.
            while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            leave(message_loop);
        }
        DestroyWindow(hwnd);
    }
}

/// The thread has no window any more, or is about to destroy it.
#[cfg(target_os = "windows")]
fn leave(message_loop: &Mutex<MessageLoop>) {
    let mut message_loop = lock(message_loop);
    if !matches!(*message_loop, MessageLoop::Stopped) {
        *message_loop = MessageLoop::Idle;
    }
}

#[cfg(all(test, target_os = "windows"))]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_dropped_monitor_ends_its_thread_and_leaves_the_others_running() {
        use std::time::Duration;
        let start = || {
            let (tx, rx) = tokio::sync::mpsc::channel(32);
            let monitor = WindowsRemovableMediaMonitor::new();
            monitor.start(tx).unwrap();
            (monitor, rx)
        };
        let (_other, mut other_events) = start();
        for wait in [0, 300] {
            let (monitor, mut events) = start();
            // Dropped while the thread starts, and while it waits for messages.
            tokio::time::sleep(Duration::from_millis(wait)).await;
            drop(monitor);
            // The channel closes when the thread is over.
            tokio::time::timeout(Duration::from_secs(5), async {
                while events.recv().await.is_some() {}
            })
            .await
            .expect("the thread ends");
        }
        let other_ended = tokio::time::timeout(Duration::from_millis(200), async {
            while other_events.recv().await.is_some() {}
        });
        assert!(other_ended.await.is_err(), "still running");
    }

    /// What `volume_unitmask` reads from a structure of the given type and claimed size that names
    /// the drives E and F.
    fn unitmask(devicetype: u32, size: usize) -> u32 {
        let volume = DevBroadcastVolume {
            dbcv_size: size as u32,
            dbcv_devicetype: devicetype,
            dbcv_reserved: 0,
            dbcv_unitmask: 0b11_0000,
            dbcv_flags: 0,
        };
        // SAFETY: the structure is complete, whatever size it claims.
        unsafe { volume_unitmask((&raw const volume).cast()) }
    }

    #[test]
    fn only_a_complete_volume_structure_names_drives() {
        const DBT_DEVTYP_PORT: u32 = 3;
        let complete = std::mem::size_of::<DevBroadcastVolume>();
        let header_only = std::mem::size_of::<DevBroadcastHdr>();

        assert_eq!(unitmask(DBT_DEVTYP_VOLUME, complete), 0b11_0000);
        assert_eq!(unitmask(DBT_DEVTYP_PORT, complete), 0);
        for too_small in [0, header_only, header_only + 3] {
            assert_eq!(unitmask(DBT_DEVTYP_VOLUME, too_small), 0, "{too_small}");
        }
    }

    #[test]
    fn each_bit_is_a_drive_letter() {
        let letters = |unitmask| drive_letters(unitmask).collect::<String>();
        assert_eq!(letters(0), "");
        assert_eq!(letters(0b11_0001), "AEF");
        // Bits past Z name no drive.
        assert_eq!(letters(1 << 25 | 1 << 26 | 1 << 31), "Z");
    }
}

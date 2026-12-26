//! Work around GPUI 0.3.0 skipping the renderer resize on the first WM_SIZE after minimizing.

use gpui::Window;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, WPARAM},
    UI::{
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::{SIZE_MINIMIZED, WM_NCDESTROY, WM_SIZE},
    },
};

const SUBCLASS_ID: usize = 1;

pub(super) fn install(window: &Window) {
    let Ok(handle) = HasWindowHandle::window_handle(window) else {
        return;
    };
    let RawWindowHandle::Win32(handle) = handle.as_raw() else {
        return;
    };
    // SAFETY: The handle belongs to this GPUI window and we are on its UI thread.
    let installed =
        unsafe { SetWindowSubclass(handle.hwnd.get() as HWND, Some(on_message), SUBCLASS_ID, 0) };
    if installed == 0 {
        eprintln!("Could not install the Windows window-restore fix.");
    }
}

unsafe extern "system" fn on_message(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    subclass_id: usize,
    was_minimized: usize,
) -> LRESULT {
    // SAFETY: Windows invokes this on the subclassed window's thread. The
    // subclass data is an integer flag and the message arguments come from Windows.
    unsafe {
        if message == WM_NCDESTROY {
            RemoveWindowSubclass(hwnd, Some(on_message), subclass_id);
        }
        if message == WM_SIZE {
            let minimized = usize::from(wparam == SIZE_MINIMIZED as WPARAM);
            if minimized != was_minimized {
                SetWindowSubclass(hwnd, Some(on_message), subclass_id, minimized);
                if minimized == 0 {
                    // The first delivery restores GPUI's frame callback and updates
                    // layout. The second also resizes its surface to the same bounds.
                    DefSubclassProc(hwnd, message, wparam, lparam);
                }
            }
        }
        DefSubclassProc(hwnd, message, wparam, lparam)
    }
}

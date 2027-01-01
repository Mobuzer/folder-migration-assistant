#[cfg(windows)]
mod imp {
    use std::thread;
    use std::time::Duration;

    const ERROR_ALREADY_EXISTS: u32 = 183;
    const SW_RESTORE: i32 = 9;

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateMutexW(
            lp_mutex_attributes: isize,
            b_initial_owner: i32,
            lp_name: *const u16,
        ) -> isize;
        fn CloseHandle(h_object: isize) -> i32;
        fn GetLastError() -> u32;
        fn FindWindowW(lp_class_name: *const u16, lp_window_name: *const u16) -> isize;
    }

    #[link(name = "user32")]
    extern "system" {
        fn ShowWindow(h_wnd: isize, n_cmd_show: i32) -> i32;
        fn BringWindowToTop(h_wnd: isize) -> i32;
        fn SetForegroundWindow(h_wnd: isize) -> i32;
    }

    fn wide(value: &str) -> Vec<u16> {
        value.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn focus_existing_window() {
        let title = wide("Folder Migration Assistant");
        for _ in 0..30 {
            unsafe {
                let hwnd = FindWindowW(std::ptr::null(), title.as_ptr());
                if hwnd != 0 {
                    ShowWindow(hwnd, SW_RESTORE);
                    BringWindowToTop(hwnd);
                    SetForegroundWindow(hwnd);
                    return;
                }
            }
            thread::sleep(Duration::from_millis(100));
        }
    }

    /// Returns true when this process owns the single-instance lock.
    pub fn acquire() -> bool {
        let name = wide("Local\\Mobuzer.FolderMigrationAssistant.SingleInstance");
        unsafe {
            let handle = CreateMutexW(0, 0, name.as_ptr());
            let err = GetLastError();
            if handle == 0 {
                return true;
            }
            if err == ERROR_ALREADY_EXISTS {
                CloseHandle(handle);
                focus_existing_window();
                return false;
            }
            // Keep the mutex handle open for the lifetime of the process.
            true
        }
    }
}

#[cfg(not(windows))]
mod imp {
    pub fn acquire() -> bool {
        true
    }
}

pub fn acquire() -> bool {
    imp::acquire()
}
//! Windows API'nin kullandığımız küçük parçası.

use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::process::Child;
use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE, INVALID_HANDLE_VALUE, SYSTEMTIME,
};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::JobObjects::*;
use windows_sys::Win32::System::SystemInformation::GetLocalTime;
use windows_sys::Win32::System::Threading::{
    CreateMutexW, OpenEventW, OpenProcess, QueryFullProcessImageNameW, SetEvent, TerminateProcess,
    EVENT_MODIFY_STATE, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONINFORMATION, MB_OK};

/// İçine konan süreçler (ve onların alt süreçleri) bu nesne kapanınca Windows tarafından öldürülür.
/// Locarust çökse ya da Görev Yöneticisi'nden kapatılsa bile arkada sahipsiz nginx/php/mysqld kalmaz.
pub struct Job(HANDLE);

// HANDLE yalnızca bir çekirdek nesnesi numarasıdır; iş parçacıkları arasında taşınabilir.
unsafe impl Send for Job {}

impl Job {
    pub fn new() -> Result<Job, String> {
        unsafe {
            let handle = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if handle.is_null() {
                return Err("Windows Job Object oluşturulamadı.".into());
            }
            let job = Job(handle);
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let ok = SetInformationJobObject(
                handle,
                JobObjectExtendedLimitInformation,
                &info as *const _ as *const _,
                std::mem::size_of_val(&info) as u32,
            );
            if ok == 0 {
                return Err("Windows Job Object ayarlanamadı.".into());
            }
            Ok(job)
        }
    }

    // ponytail: spawn ile atama arasında mikro saniyelik bir aralık var; o arada açılan
    // torun süreç job dışında kalabilir. Sorun olursa CREATE_SUSPENDED + ResumeThread'e geç.
    pub fn add(&self, child: &Child) {
        unsafe {
            AssignProcessToJobObject(self.0, child.as_raw_handle() as HANDLE);
        }
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.0);
        }
    }
}

/// MySQL ve MariaDB Windows'ta "MySQLShutdown<pid>" olayı tetiklenince düzgün kapanır.
/// Parola gerektirmez; öldürmenin aksine InnoDB verisini bozmaz.
pub fn signal_mysql_shutdown(pid: u32) -> bool {
    let name: Vec<u16> = format!("MySQLShutdown{pid}").encode_utf16().chain([0]).collect();
    unsafe {
        let event = OpenEventW(EVENT_MODIFY_STATE, 0, name.as_ptr());
        if event.is_null() {
            return false;
        }
        let ok = SetEvent(event) != 0;
        CloseHandle(event);
        ok
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

/// Aynı klasörden ikinci kopya açılmasın (iki kopya aynı portları ve veriyi kapışır).
/// Farklı klasörlerdeki kurulumlar birbirini engellemez. Mutex süreç boyunca bilerek açık kalır.
pub fn single_instance(home: &Path) -> bool {
    let key: String = home
        .to_string_lossy()
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    let name = wide(&format!("Local\\Locarust-{key}"));
    unsafe {
        let handle = CreateMutexW(std::ptr::null(), 0, name.as_ptr());
        !handle.is_null() && GetLastError() != ERROR_ALREADY_EXISTS
    }
}

pub fn message_box(text: &str) {
    let (text, title) = (wide(text), wide("Locarust"));
    unsafe {
        MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), MB_OK | MB_ICONINFORMATION);
    }
}

/// Exe yolu `dir` altında olan çalışan süreçler: (pid, exe yolu).
pub fn processes_under(dir: &Path) -> Vec<(u32, PathBuf)> {
    let prefix = dir.to_string_lossy().to_lowercase().replace('/', "\\");
    let mut found = Vec::new();
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE {
            return found;
        }
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut more = Process32FirstW(snap, &mut entry) != 0;
        while more {
            let pid = entry.th32ProcessID;
            let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if !process.is_null() {
                let mut buf = [0u16; 1024];
                let mut len = buf.len() as u32;
                if QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, buf.as_mut_ptr(), &mut len) != 0 {
                    let path = PathBuf::from(OsString::from_wide(&buf[..len as usize]));
                    if path.to_string_lossy().to_lowercase().starts_with(&prefix) {
                        found.push((pid, path));
                    }
                }
                CloseHandle(process);
            }
            more = Process32NextW(snap, &mut entry) != 0;
        }
        CloseHandle(snap);
    }
    found
}

pub fn kill(pid: u32) {
    unsafe {
        let process = OpenProcess(PROCESS_TERMINATE, 0, pid);
        if !process.is_null() {
            TerminateProcess(process, 1);
            CloseHandle(process);
        }
    }
}

/// Dosya adlarında kullanılacak yerel zaman: 2026-12-01_14-30-05
pub fn stamp() -> String {
    let mut t: SYSTEMTIME = unsafe { std::mem::zeroed() };
    unsafe { GetLocalTime(&mut t) };
    format!(
        "{:04}-{:02}-{:02}_{:02}-{:02}-{:02}",
        t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond
    )
}

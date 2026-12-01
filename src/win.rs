//! The small part of the Windows API we use.

use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::process::Child;
use windows_sys::Win32::Foundation::{
    CloseHandle, HANDLE, INVALID_HANDLE_VALUE, SYSTEMTIME,
};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::JobObjects::*;
use windows_sys::Win32::System::SystemInformation::GetLocalTime;
use windows_sys::Win32::System::Threading::{
    OpenEventW, OpenProcess, QueryFullProcessImageNameW, SetEvent, TerminateProcess,
    EVENT_MODIFY_STATE, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE,
};

/// Processes put in it (and their children) are killed by Windows when this object closes.
/// Even if Locarust crashes or is ended from Task Manager, no orphan nginx/php/mysqld is left.
pub struct Job(HANDLE);

// A HANDLE is just a kernel object number; it can move between threads.
unsafe impl Send for Job {}

impl Job {
    pub fn new() -> Result<Job, String> {
        unsafe {
            let handle = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if handle.is_null() {
                return Err("CreateJobObject failed.".into());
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
                return Err("SetInformationJobObject failed.".into());
            }
            Ok(job)
        }
    }

    // ponytail: there are microseconds between spawn and assignment; a grandchild started in
    // that gap can escape the job. If that ever bites, switch to CREATE_SUSPENDED + ResumeThread.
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

/// MariaDB on Windows shuts down cleanly when the "MySQLShutdown<pid>" event is set.
/// Needs no password and, unlike killing, never corrupts InnoDB data.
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

/// Running processes whose exe is under `dir`: (pid, exe path).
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

/// The process's working set in bytes; 0 when unreadable.
pub fn working_set(pid: u32) -> u64 {
    use windows_sys::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            return 0;
        }
        let mut counters: PROCESS_MEMORY_COUNTERS = std::mem::zeroed();
        counters.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
        let ok = K32GetProcessMemoryInfo(process, &mut counters, counters.cb) != 0;
        CloseHandle(process);
        if ok { counters.WorkingSetSize as u64 } else { 0 }
    }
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

/// Local time for file names: 2026-12-01_14-30-05
pub fn stamp() -> String {
    let mut t: SYSTEMTIME = unsafe { std::mem::zeroed() };
    unsafe { GetLocalTime(&mut t) };
    format!(
        "{:04}-{:02}-{:02}_{:02}-{:02}-{:02}",
        t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond
    )
}

/// A variable in HKCU\Environment: (value, registry type). Read unexpanded (%USERPROFILE% is kept).
pub fn user_env(name: &str) -> Option<(String, u32)> {
    use windows_sys::Win32::System::Registry::*;
    let (key, value) = (to_wide("Environment"), to_wide(name));
    let mut kind = 0u32;
    let mut size = 0u32;
    let flags = RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ | RRF_NOEXPAND;
    unsafe {
        if RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), value.as_ptr(), flags, &mut kind, std::ptr::null_mut(), &mut size) != 0 {
            return None;
        }
        let mut buf = vec![0u16; size as usize / 2 + 1];
        if RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), value.as_ptr(), flags, &mut kind, buf.as_mut_ptr().cast(), &mut size) != 0 {
            return None;
        }
        let len = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
        Some((String::from_utf16_lossy(&buf[..len]), kind))
    }
}

/// Writes to HKCU\Environment and tells running programs the environment changed.
pub fn set_user_env(name: &str, value: &str, kind: u32) -> Result<(), String> {
    use windows_sys::Win32::System::Registry::*;
    use windows_sys::Win32::UI::WindowsAndMessaging::{SendMessageTimeoutW, HWND_BROADCAST, SMTO_ABORTIFHUNG, WM_SETTINGCHANGE};
    let kind = if kind == REG_SZ { REG_SZ } else { REG_EXPAND_SZ };
    let (key, name_w, data) = (to_wide("Environment"), to_wide(name), to_wide(value));
    unsafe {
        let rc = RegSetKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name_w.as_ptr(), kind, data.as_ptr().cast(), (data.len() * 2) as u32);
        if rc != 0 {
            return Err(t!("Could not write PATH (code {code}).", code = rc));
        }
        let env = to_wide("Environment");
        SendMessageTimeoutW(HWND_BROADCAST, WM_SETTINGCHANGE, 0, env.as_ptr() as isize, SMTO_ABORTIFHUNG, 5000, std::ptr::null_mut());
    }
    Ok(())
}

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

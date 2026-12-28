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
            if let Some(path) = exe_path(pid) {
                if path.to_string_lossy().to_lowercase().starts_with(&prefix) {
                    found.push((pid, path));
                }
            }
            more = Process32NextW(snap, &mut entry) != 0;
        }
        CloseHandle(snap);
    }
    found
}

/// The exe of a running process; None when it is gone or protected (System, services of other users).
pub fn exe_path(pid: u32) -> Option<PathBuf> {
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            return None;
        }
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, buf.as_mut_ptr(), &mut len) != 0;
        CloseHandle(process);
        ok.then(|| PathBuf::from(OsString::from_wide(&buf[..len as usize])))
    }
}

/// The PID listening on a local TCP port (IPv4 or IPv6), from the system's connection table.
pub fn port_owner(port: u16) -> Option<u32> {
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        GetExtendedTcpTable, MIB_TCP6TABLE_OWNER_PID, MIB_TCPTABLE_OWNER_PID, TCP_TABLE_OWNER_PID_LISTENER,
    };
    const AF_INET: u32 = 2;
    const AF_INET6: u32 = 23;
    for family in [AF_INET, AF_INET6] {
        let mut size = 0u32;
        unsafe { GetExtendedTcpTable(std::ptr::null_mut(), &mut size, 0, family, TCP_TABLE_OWNER_PID_LISTENER, 0) };
        // u32 elements keep the table aligned; a little headroom in case it grew meanwhile.
        let mut buf = vec![0u32; size as usize / 4 + 256];
        size = (buf.len() * 4) as u32;
        if unsafe { GetExtendedTcpTable(buf.as_mut_ptr().cast(), &mut size, 0, family, TCP_TABLE_OWNER_PID_LISTENER, 0) } != 0 {
            continue;
        }
        // Ports are stored in network byte order in the low 16 bits.
        let local = |p: u32| u16::from_be(p as u16);
        let pid = unsafe {
            if family == AF_INET {
                let t = &*(buf.as_ptr() as *const MIB_TCPTABLE_OWNER_PID);
                std::slice::from_raw_parts(t.table.as_ptr(), t.dwNumEntries as usize)
                    .iter()
                    .find(|r| local(r.dwLocalPort) == port)
                    .map(|r| r.dwOwningPid)
            } else {
                let t = &*(buf.as_ptr() as *const MIB_TCP6TABLE_OWNER_PID);
                std::slice::from_raw_parts(t.table.as_ptr(), t.dwNumEntries as usize)
                    .iter()
                    .find(|r| local(r.dwLocalPort) == port)
                    .map(|r| r.dwOwningPid)
            }
        };
        if pid.is_some() {
            return pid;
        }
    }
    None
}

/// "httpd.exe (PID 5880)" for the program listening on the port.
pub fn port_user(port: u16) -> Option<(u32, String)> {
    let pid = port_owner(port)?;
    let name = match pid {
        4 => "System (http.sys: IIS or a Windows service)".to_string(),
        _ => exe_path(pid).and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned())).unwrap_or_else(|| "?".into()),
    };
    Some((pid, name))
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

/// Opens a web address, file or folder with the program Windows associates with it
/// (explorer.exe misreads addresses that contain "/" options such as ?route=/x).
pub fn shell_open(target: &str) -> Result<(), String> {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    let (verb, file) = (to_wide("open"), to_wide(target));
    let code = unsafe { ShellExecuteW(std::ptr::null_mut(), verb.as_ptr(), file.as_ptr(), std::ptr::null(), std::ptr::null(), 1) };
    // Values above 32 mean success.
    if code as isize > 32 { Ok(()) } else { Err(t!("Could not open {target}.", target = target)) }
}

/// Free bytes on the drive holding `path` (0 when unknown).
pub fn free_space(path: &std::path::Path) -> u64 {
    use std::os::windows::ffi::OsStrExt;
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    let mut free = 0u64;
    let ok = unsafe {
        windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(wide.as_ptr(), &mut free, std::ptr::null_mut(), std::ptr::null_mut())
    };
    if ok != 0 { free } else { 0 }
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

#[cfg(test)]
mod tests {
    #[test]
    fn port_owner_finds_this_process() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        assert_eq!(super::port_owner(port), Some(std::process::id()));
        drop(listener);
        assert_eq!(super::port_owner(port), None);
    }
}

/// FILETIME ticks (100 ns since 1601) at the Unix epoch.
const EPOCH_TICKS: u64 = 116_444_736_000_000_000;

fn filetime(ticks: u64) -> windows_sys::Win32::Foundation::FILETIME {
    windows_sys::Win32::Foundation::FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 }
}

/// A file's time of last change as zip stores it: local [year, month, day, hour, minute, second].
pub fn dos_time(meta: &std::fs::Metadata) -> [u16; 6] {
    use std::os::windows::fs::MetadataExt;
    use windows_sys::Win32::{Storage::FileSystem::FileTimeToLocalFileTime, System::Time::FileTimeToSystemTime};
    let utc = filetime(meta.last_write_time());
    let mut local = filetime(0);
    let mut t: SYSTEMTIME = unsafe { std::mem::zeroed() };
    unsafe {
        FileTimeToLocalFileTime(&utc, &mut local);
        FileTimeToSystemTime(&local, &mut t);
    }
    [t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond]
}

pub fn from_dos_time([year, month, day, hour, minute, second]: [u16; 6]) -> Option<std::time::SystemTime> {
    use windows_sys::Win32::{Storage::FileSystem::LocalFileTimeToFileTime, System::Time::SystemTimeToFileTime};
    let t = SYSTEMTIME { wYear: year, wMonth: month, wDayOfWeek: 0, wDay: day, wHour: hour, wMinute: minute, wSecond: second, wMilliseconds: 0 };
    let (mut local, mut utc) = (filetime(0), filetime(0));
    if unsafe { SystemTimeToFileTime(&t, &mut local) == 0 || LocalFileTimeToFileTime(&local, &mut utc) == 0 } {
        return None;
    }
    let ticks = (u64::from(utc.dwHighDateTime) << 32 | u64::from(utc.dwLowDateTime)).checked_sub(EPOCH_TICKS)?;
    Some(std::time::UNIX_EPOCH + std::time::Duration::from_nanos(ticks * 100))
}

/// Text in the console's (OEM) code page: 857 on a Turkish Windows.
pub fn oem_text(bytes: &[u8]) -> String {
    use windows_sys::Win32::Globalization::{CP_OEMCP, MultiByteToWideChar};
    let mut wide = vec![0u16; bytes.len()];
    let n = unsafe { MultiByteToWideChar(CP_OEMCP, 0, bytes.as_ptr(), bytes.len() as i32, wide.as_mut_ptr(), wide.len() as i32) };
    String::from_utf16_lossy(&wide[..n.max(0) as usize])
}

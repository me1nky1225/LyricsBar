//! 跨进程只读内存访问（仅使用查询与读取权限，绝不请求或调用任何写入接口）。

use std::ffi::c_void;
use std::fs;
use std::mem::{size_of, zeroed};
use std::time::SystemTime;

use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::Diagnostics::Debug::ReadProcessMemory;
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Module32FirstW, Module32NextW, Process32FirstW, Process32NextW,
    MODULEENTRY32W, PROCESSENTRY32W, TH32CS_SNAPMODULE, TH32CS_SNAPMODULE32, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Memory::{
    VirtualQueryEx, MEMORY_BASIC_INFORMATION, MEM_COMMIT, PAGE_EXECUTE_READ,
    PAGE_EXECUTE_READWRITE, PAGE_EXECUTE_WRITECOPY, PAGE_GUARD, PAGE_READONLY, PAGE_READWRITE,
    PAGE_WRITECOPY,
};
use windows::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_QUERY_INFORMATION, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_VM_READ,
};

use crate::log;

#[derive(Clone, Debug)]
pub struct ProcessCandidate {
    pub pid: u32,
    pub private_bytes: u64,
}

pub struct ProcessMemoryReader {
    handle: HANDLE,
}

unsafe impl Send for ProcessMemoryReader {}

impl ProcessMemoryReader {
    /// 以严格只读权限（`PROCESS_QUERY_INFORMATION | PROCESS_VM_READ`）打开目标进程。
    pub fn try_open(pid: u32) -> Option<Self> {
        let handle =
            unsafe { OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, false, pid) };
        match handle {
            Ok(h) if !h.is_invalid() => Some(Self { handle: h }),
            Ok(_) => None,
            Err(err) => {
                log::warn(
                    log::category::MEDIA,
                    format!(
                        "无法读取播放器进程内存（OpenProcess 失败，Win32 {}），歌词将退回本地计时。",
                        err.code().0
                    ),
                );
                None
            }
        }
    }

    pub fn read(&self, addr: usize, buf: &mut [u8]) -> usize {
        if addr == 0 || buf.is_empty() {
            return 0;
        }
        let mut bytes_read = 0usize;
        let ok = unsafe {
            ReadProcessMemory(
                self.handle,
                addr as *const c_void,
                buf.as_mut_ptr() as *mut c_void,
                buf.len(),
                Some(&mut bytes_read),
            )
        };
        if ok.is_ok() {
            bytes_read
        } else {
            0
        }
    }

    pub fn read_exact(&self, addr: usize, buf: &mut [u8]) -> bool {
        self.read(addr, buf) == buf.len()
    }

    pub fn read_i16(&self, addr: usize) -> Option<i16> {
        let mut b = [0u8; 2];
        self.read_exact(addr, &mut b)
            .then(|| i16::from_le_bytes(b))
    }

    pub fn read_i32(&self, addr: usize) -> Option<i32> {
        let mut b = [0u8; 4];
        self.read_exact(addr, &mut b)
            .then(|| i32::from_le_bytes(b))
    }

    pub fn read_i64(&self, addr: usize) -> Option<i64> {
        let mut b = [0u8; 8];
        self.read_exact(addr, &mut b)
            .then(|| i64::from_le_bytes(b))
    }

    pub fn read_f64(&self, addr: usize) -> Option<f64> {
        let mut b = [0u8; 8];
        self.read_exact(addr, &mut b)
            .then(|| f64::from_le_bytes(b))
    }

    /// 枚举可写可读且已提交、无 `PAGE_GUARD`、不超过 `max_region_bytes` 的内存区域。
    /// 刻意不过滤 `MEM_PRIVATE` / `MEM_MAPPED`，以便覆盖 Chromium 共享内存。
    pub fn enumerate_scannable_regions(&self, max_region_bytes: usize) -> Vec<(usize, usize)> {
        let mut out = Vec::new();
        let mut address: usize = 0;
        let mbi_size = size_of::<MEMORY_BASIC_INFORMATION>();

        loop {
            let mut mbi: MEMORY_BASIC_INFORMATION = unsafe { zeroed() };
            let ret = unsafe {
                VirtualQueryEx(
                    self.handle,
                    Some(address as *const c_void),
                    &mut mbi,
                    mbi_size,
                )
            };
            if ret == 0 {
                break;
            }
            let size = mbi.RegionSize;
            if size == 0 {
                break;
            }

            let basic = mbi.Protect.0 & 0xFF;
            let readable = mbi.State == MEM_COMMIT
                && (mbi.Protect.0 & PAGE_GUARD.0) == 0
                && matches!(
                    basic,
                    x if x == PAGE_READONLY.0
                        || x == PAGE_READWRITE.0
                        || x == PAGE_WRITECOPY.0
                        || x == PAGE_EXECUTE_READ.0
                        || x == PAGE_EXECUTE_READWRITE.0
                        || x == PAGE_EXECUTE_WRITECOPY.0
                );

            if readable && basic == PAGE_READWRITE.0 && size <= max_region_bytes {
                out.push((mbi.BaseAddress as usize, size));
            }

            match (mbi.BaseAddress as usize).checked_add(size) {
                Some(next) if next > address => address = next,
                _ => break,
            }
        }

        out
    }
}

impl Drop for ProcessMemoryReader {
    fn drop(&mut self) {
        if !self.handle.is_invalid() {
            unsafe {
                let _ = CloseHandle(self.handle);
            }
        }
    }
}

/// 枚举指定名称的进程（按私有内存降序取前 `max_candidates` 个）。
pub fn find_processes_by_name(name_without_ext: &str, max_candidates: usize) -> Vec<ProcessCandidate> {
    let target_exe = format!("{}.exe", name_without_ext).to_lowercase();
    let Ok(snap) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else {
        return Vec::new();
    };

    let mut candidates = Vec::new();
    let mut entry: PROCESSENTRY32W = unsafe { zeroed() };
    entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;

    if unsafe { Process32FirstW(snap, &mut entry) }.is_ok() {
        loop {
            let exe = wide_z_to_string(&entry.szExeFile).to_lowercase();
            if exe == target_exe || exe == name_without_ext.to_lowercase() {
                let pid = entry.th32ProcessID;
                let private_bytes = query_private_bytes(pid);
                candidates.push(ProcessCandidate { pid, private_bytes });
            }
            if unsafe { Process32NextW(snap, &mut entry) }.is_err() {
                break;
            }
        }
    }

    unsafe {
        let _ = CloseHandle(snap);
    }

    candidates.sort_by(|a, b| b.private_bytes.cmp(&a.private_bytes));
    candidates.truncate(max_candidates);
    candidates
}

fn query_private_bytes(pid: u32) -> u64 {
    let Ok(handle) = (unsafe {
        OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_VM_READ,
            false,
            pid,
        )
    }) else {
        return 0;
    };

    let mut counters: PROCESS_MEMORY_COUNTERS_EX = unsafe { zeroed() };
    counters.cb = size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
    let ok = unsafe {
        K32GetProcessMemoryInfo(
            handle,
            (&mut counters as *mut PROCESS_MEMORY_COUNTERS_EX).cast(),
            counters.cb,
        )
    };
    unsafe {
        let _ = CloseHandle(handle);
    }
    if ok.as_bool() {
        counters.PrivateUsage as u64
    } else {
        0
    }
}

/// 在目标进程里查找模块基址与路径说明。
pub fn find_module_base(pid: u32, module_name: &str) -> Option<(usize, String)> {
    let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPMODULE | TH32CS_SNAPMODULE32, pid) }
        .ok()?;

    let mut entry: MODULEENTRY32W = unsafe { zeroed() };
    entry.dwSize = size_of::<MODULEENTRY32W>() as u32;
    let mut found = None;

    if unsafe { Module32FirstW(snap, &mut entry) }.is_ok() {
        loop {
            let mod_name = wide_z_to_string(&entry.szModule);
            if mod_name.eq_ignore_ascii_case(module_name) {
                let exe_path = wide_z_to_string(&entry.szExePath);
                let desc = describe_module_file(&exe_path);
                found = Some((entry.modBaseAddr as usize, desc));
                break;
            }
            if unsafe { Module32NextW(snap, &mut entry) }.is_err() {
                break;
            }
        }
    }

    unsafe {
        let _ = CloseHandle(snap);
    }

    found
}

fn describe_module_file(path: &str) -> String {
    if path.is_empty() {
        return String::new();
    }
    if let Ok(meta) = fs::metadata(path) {
        if let Ok(modified) = meta.modified() {
            let secs = modified
                .duration_since(SystemTime::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            return format!("{path}（{} 字节, mtime={}）", meta.len(), secs);
        }
        return format!("{path}（{} 字节）", meta.len());
    }
    path.to_string()
}

fn wide_z_to_string(slice: &[u16]) -> String {
    let end = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
    String::from_utf16_lossy(&slice[..end])
}

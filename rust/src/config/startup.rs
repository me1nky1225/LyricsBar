//! 开机自启动注册表项（`HKCU\Software\Microsoft\Windows\CurrentVersion\Run`），支持自愈。

use std::ptr::null_mut;

use windows::core::{PCWSTR, PWSTR};
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW,
    RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_OPTION_NON_VOLATILE,
    REG_SAM_FLAGS, REG_SZ, REG_VALUE_TYPE,
};

use crate::log;
use crate::util::WideStr;

const RUN_KEY_PATH: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const VALUE_NAME: &str = "LyricsBar";

pub fn resolve_launch_command() -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    let path = exe.to_string_lossy();
    if path.is_empty() {
        return None;
    }
    Some(format!("\"{path}\""))
}

pub fn is_enabled() -> bool {
    let Some(expected) = resolve_launch_command() else {
        return false;
    };
    match read_existing_value() {
        Ok(Some(existing)) => existing.trim().eq_ignore_ascii_case(&expected),
        Ok(None) => false,
        Err(err) => {
            log::warn(
                log::category::STARTUP,
                format!("读取登录启动项失败: {err}"),
            );
            false
        }
    }
}

pub fn try_set_enabled(enabled: bool) -> Result<(), String> {
    let subkey = WideStr::new(RUN_KEY_PATH);
    let value_name = WideStr::new(VALUE_NAME);
    let mut hkey = HKEY::default();

    let status = unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            subkey.as_pcwstr(),
            Some(0),
            None,
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE,
            None,
            &mut hkey,
            None,
        )
    };
    if status.is_err() {
        return Err(format!("打不开注册表启动项键（Win32 {}）。", status.0));
    }

    let result = if !enabled {
        let del = unsafe { RegDeleteValueW(hkey, value_name.as_pcwstr()) };
        if del.is_ok() || del.0 == 2 {
            log::info(log::category::STARTUP, "已移除登录启动项。");
            Ok(())
        } else {
            Err(format!("移除登录启动项失败（Win32 {}）。", del.0))
        }
    } else if let Some(command) = resolve_launch_command() {
        let wide = WideStr::new(&command);
        let bytes: &[u8] = unsafe {
            std::slice::from_raw_parts(wide.as_ptr() as *const u8, wide.as_slice().len() * 2)
        };
        let set = unsafe { RegSetValueExW(hkey, value_name.as_pcwstr(), Some(0), REG_SZ, Some(bytes)) };
        if set.is_ok() {
            log::info(
                log::category::STARTUP,
                format!("已写入登录启动项：{command}"),
            );
            Ok(())
        } else {
            Err(format!("写入登录启动项失败（Win32 {}）。", set.0))
        }
    } else {
        Err("取不到当前程序路径，无法写入启动项。".to_string())
    };

    unsafe {
        let _ = RegCloseKey(hkey);
    }
    if let Err(ref e) = result {
        log::error(log::category::STARTUP, e.clone());
    }
    result
}

/// 启动时自愈：启动项存在但指向旧路径（挪过文件/改过名）时自动更新为当前路径。
pub fn sync_if_stale() {
    let Ok(Some(existing)) = read_existing_value() else {
        return;
    };
    if existing.trim().is_empty() {
        return;
    }
    let Some(expected) = resolve_launch_command() else {
        return;
    };
    if existing.trim().eq_ignore_ascii_case(&expected) {
        return;
    }

    if let Err(err) = write_value(&expected) {
        log::warn(
            log::category::STARTUP,
            format!("更新登录启动项失败: {err}"),
        );
    } else {
        log::info(
            log::category::STARTUP,
            format!("登录启动项指向旧路径，已更新：{existing} → {expected}"),
        );
    }
}

fn read_existing_value() -> Result<Option<String>, String> {
    let subkey = WideStr::new(RUN_KEY_PATH);
    let value_name = WideStr::new(VALUE_NAME);
    let mut hkey = HKEY::default();

    let open = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            subkey.as_pcwstr(),
            Some(0),
            KEY_READ,
            &mut hkey,
        )
    };
    if open.0 == 2 {
        return Ok(None);
    }
    if open.is_err() {
        return Err(format!("RegOpenKeyExW 失败（{}）", open.0));
    }

    let mut val_type = REG_VALUE_TYPE(0);
    let mut byte_len = 0u32;
    let query_size = unsafe {
        RegQueryValueExW(
            hkey,
            value_name.as_pcwstr(),
            None,
            Some(&mut val_type),
            None,
            Some(&mut byte_len),
        )
    };
    if query_size.0 == 2 || byte_len == 0 {
        unsafe {
            let _ = RegCloseKey(hkey);
        }
        return Ok(None);
    }
    if query_size.is_err() {
        unsafe {
            let _ = RegCloseKey(hkey);
        }
        return Err(format!("RegQueryValueExW 失败（{}）", query_size.0));
    }

    let u16_len = (byte_len as usize).div_ceil(2);
    let mut buf = vec![0u16; u16_len + 1];
    let mut actual_bytes = (buf.len() * 2) as u32;
    let query_data = unsafe {
        RegQueryValueExW(
            hkey,
            value_name.as_pcwstr(),
            None,
            Some(&mut val_type),
            Some(buf.as_mut_ptr() as *mut u8),
            Some(&mut actual_bytes),
        )
    };
    unsafe {
        let _ = RegCloseKey(hkey);
    }
    if query_data.is_err() {
        return Err(format!("RegQueryValueExW 读取失败（{}）", query_data.0));
    }

    let _ = null_mut::<PWSTR>;
    let _ = PCWSTR::null();
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    Ok(Some(String::from_utf16_lossy(&buf[..end])))
}

fn write_value(command: &str) -> Result<(), String> {
    let subkey = WideStr::new(RUN_KEY_PATH);
    let value_name = WideStr::new(VALUE_NAME);
    let mut hkey = HKEY::default();
    let open = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            subkey.as_pcwstr(),
            Some(0),
            REG_SAM_FLAGS(KEY_WRITE.0),
            &mut hkey,
        )
    };
    if open.is_err() {
        return Err(format!("RegOpenKeyExW 写失败（{}）", open.0));
    }
    let wide = WideStr::new(command);
    let bytes: &[u8] = unsafe {
        std::slice::from_raw_parts(wide.as_ptr() as *const u8, wide.as_slice().len() * 2)
    };
    let set = unsafe { RegSetValueExW(hkey, value_name.as_pcwstr(), Some(0), REG_SZ, Some(bytes)) };
    unsafe {
        let _ = RegCloseKey(hkey);
    }
    if set.is_ok() {
        Ok(())
    } else {
        Err(format!("RegSetValueExW 失败（{}）", set.0))
    }
}

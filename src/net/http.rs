//! WinHTTP 同步请求封装：支持超时、HTTPS、gzip/deflate 自动解压。

use std::ffi::c_void;

use windows::core::PCWSTR;
use windows::Win32::Networking::WinHttp::{
    WinHttpCloseHandle, WinHttpConnect, WinHttpCrackUrl, WinHttpOpen, WinHttpOpenRequest,
    WinHttpQueryDataAvailable, WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse,
    WinHttpSendRequest, WinHttpSetOption, WinHttpSetTimeouts, URL_COMPONENTS,
    WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_DECOMPRESSION_FLAG_DEFLATE,
    WINHTTP_DECOMPRESSION_FLAG_GZIP, WINHTTP_FLAG_SECURE, WINHTTP_OPEN_REQUEST_FLAGS,
    WINHTTP_OPTION_DECOMPRESSION, WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE,
};

use crate::util::WideStr;

struct InternetHandle(*mut c_void);

impl Drop for InternetHandle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                let _ = WinHttpCloseHandle(self.0);
            }
        }
    }
}

pub struct HttpResponse {
    pub status: u32,
    pub body: Vec<u8>,
}

impl HttpResponse {
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
}

pub fn get(url: &str, headers: &[(&str, &str)], timeout_ms: u32) -> Result<HttpResponse, String> {
    request("GET", url, headers, None, timeout_ms)
}

pub fn post(
    url: &str,
    headers: &[(&str, &str)],
    body: &[u8],
    timeout_ms: u32,
) -> Result<HttpResponse, String> {
    request("POST", url, headers, Some(body), timeout_ms)
}

fn request(
    method: &str,
    url: &str,
    headers: &[(&str, &str)],
    body: Option<&[u8]>,
    timeout_ms: u32,
) -> Result<HttpResponse, String> {
    let url_wide: Vec<u16> = url.encode_utf16().collect();
    let mut host_buf = vec![0u16; 256];
    let mut path_buf = vec![0u16; 4096];
    let mut extra_buf = vec![0u16; 4096];
    let mut parts = URL_COMPONENTS {
        dwStructSize: std::mem::size_of::<URL_COMPONENTS>() as u32,
        lpszHostName: windows::core::PWSTR(host_buf.as_mut_ptr()),
        dwHostNameLength: host_buf.len() as u32,
        lpszUrlPath: windows::core::PWSTR(path_buf.as_mut_ptr()),
        dwUrlPathLength: path_buf.len() as u32,
        lpszExtraInfo: windows::core::PWSTR(extra_buf.as_mut_ptr()),
        dwExtraInfoLength: extra_buf.len() as u32,
        ..Default::default()
    };

    unsafe {
        WinHttpCrackUrl(&url_wide, 0, &mut parts)
            .map_err(|e| format!("WinHttpCrackUrl failed: {e}"))?;
    }

    let host = String::from_utf16_lossy(&host_buf[..parts.dwHostNameLength as usize]);
    let mut full_path = String::from_utf16_lossy(&path_buf[..parts.dwUrlPathLength as usize]);
    if parts.dwExtraInfoLength > 0 {
        full_path.push_str(&String::from_utf16_lossy(
            &extra_buf[..parts.dwExtraInfoLength as usize],
        ));
    }
    if full_path.is_empty() {
        full_path.push('/');
    }

    let is_https = parts.nScheme.0 == 2; // INTERNET_SCHEME_HTTPS
    let agent = WideStr::new("LyricsBar/1.7");
    let session = unsafe {
        WinHttpOpen(
            agent.as_pcwstr(),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        )
    };
    if session.is_null() {
        return Err("WinHttpOpen failed".to_string());
    }
    let _session_guard = InternetHandle(session);

    let timeout = timeout_ms.min(i32::MAX as u32) as i32;
    unsafe {
        let _ = WinHttpSetTimeouts(session, timeout, timeout, timeout, timeout);
    }

    let host_w = WideStr::new(&host);
    let conn = unsafe { WinHttpConnect(session, host_w.as_pcwstr(), parts.nPort, 0) };
    if conn.is_null() {
        return Err("WinHttpConnect failed".to_string());
    }
    let _conn_guard = InternetHandle(conn);

    let verb_w = WideStr::new(method);
    let path_w = WideStr::new(&full_path);
    let flags = if is_https {
        WINHTTP_FLAG_SECURE
    } else {
        WINHTTP_OPEN_REQUEST_FLAGS(0)
    };
    let req = unsafe {
        WinHttpOpenRequest(
            conn,
            verb_w.as_pcwstr(),
            path_w.as_pcwstr(),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null_mut(),
            flags,
        )
    };
    if req.is_null() {
        return Err("WinHttpOpenRequest failed".to_string());
    }
    let _req_guard = InternetHandle(req);

    let decomp: u32 = WINHTTP_DECOMPRESSION_FLAG_GZIP | WINHTTP_DECOMPRESSION_FLAG_DEFLATE;
    unsafe {
        let _ = WinHttpSetOption(
            Some(req),
            WINHTTP_OPTION_DECOMPRESSION,
            Some(&decomp.to_le_bytes()),
        );
    }

    let mut header_str = String::new();
    for (k, v) in headers {
        header_str.push_str(k);
        header_str.push_str(": ");
        header_str.push_str(v);
        header_str.push_str("\r\n");
    }
    let headers_w: Vec<u16> = header_str.encode_utf16().collect();
    let (hdr_slice, _has_hdr) = if headers_w.is_empty() {
        (None, false)
    } else {
        (Some(headers_w.as_slice()), true)
    };

    let (body_ptr, body_len) = match body {
        Some(b) if !b.is_empty() => (Some(b.as_ptr() as *const c_void), b.len() as u32),
        _ => (None, 0),
    };

    unsafe {
        WinHttpSendRequest(req, hdr_slice, body_ptr, body_len, body_len, 0)
            .map_err(|e| format!("WinHttpSendRequest failed: {e}"))?;
        WinHttpReceiveResponse(req, std::ptr::null_mut())
            .map_err(|e| format!("WinHttpReceiveResponse failed: {e}"))?;
    }

    let mut status: u32 = 0;
    let mut status_len = std::mem::size_of::<u32>() as u32;
    unsafe {
        let _ = WinHttpQueryHeaders(
            req,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some(&mut status as *mut u32 as *mut c_void),
            &mut status_len,
            std::ptr::null_mut(),
        );
    }

    let mut response_body = Vec::new();
    let mut buffer = [0u8; 8192];
    loop {
        let mut available = 0u32;
        unsafe {
            WinHttpQueryDataAvailable(req, &mut available)
                .map_err(|e| format!("WinHttpQueryDataAvailable failed: {e}"))?;
        }
        if available == 0 {
            break;
        }
        let to_read = (available as usize).min(buffer.len()) as u32;
        let mut read = 0u32;
        unsafe {
            WinHttpReadData(req, buffer.as_mut_ptr() as *mut c_void, to_read, &mut read)
                .map_err(|e| format!("WinHttpReadData failed: {e}"))?;
        }
        if read == 0 {
            break;
        }
        response_body.extend_from_slice(&buffer[..read as usize]);
    }

    Ok(HttpResponse {
        status,
        body: response_body,
    })
}

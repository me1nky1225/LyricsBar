use windows::core::PCWSTR;

/// 以 NUL 结尾的 UTF-16 字符串，生命周期内持有缓冲区，供 Win32 的 `PCWSTR` 参数使用。
pub struct WideStr {
    buf: Vec<u16>,
}

impl WideStr {
    pub fn new(value: &str) -> Self {
        let mut buf: Vec<u16> = value.encode_utf16().collect();
        buf.push(0);
        Self { buf }
    }

    pub fn as_pcwstr(&self) -> PCWSTR {
        PCWSTR(self.buf.as_ptr())
    }

    pub fn as_ptr(&self) -> *const u16 {
        self.buf.as_ptr()
    }

    pub fn as_slice(&self) -> &[u16] {
        &self.buf
    }
}

/// 把 Win32 写入的 UTF-16 缓冲区转回 `String`（遇到 NUL 截断）。
pub fn wide_to_string(buffer: &[u16]) -> String {
    let end = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
    String::from_utf16_lossy(&buffer[..end])
}

//! 网络与加解密原语：基于 Windows 原生 WinHTTP 与 CNG (BCrypt)，零额外依赖。

pub mod crypto;
pub mod http;
pub mod inflate;

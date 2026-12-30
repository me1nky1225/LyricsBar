//! 极简 PNG 编码器，只给 `--render-preview` 用。
//!
//! 预览图是不透明的（底下垫了 `#202020`），所以预乘与直通 alpha 等价，这里直接把 BGRA 换成 RGBA 写出；
//! 压缩用 zlib 的"存储块"（不做任何压缩）：几百乘几十像素的图压不压都只有一百多 KB，
//! 换来的是不引入任何第三方图像库，也不需要为几十张预览图多拖一段 WIC 代码进来。

use std::fs::File;
use std::io::{self, Write};
use std::path::Path;

/// 把预乘 BGRA 像素编码成 PNG 字节。
pub fn encode_bgra(width: u32, height: u32, bgra: &[u8]) -> Vec<u8> {
    let mut rgba = Vec::with_capacity(bgra.len());
    for pixel in bgra.chunks_exact(4) {
        rgba.extend_from_slice(&[pixel[2], pixel[1], pixel[0], pixel[3]]);
    }

    let mut png = Vec::new();
    png.extend_from_slice(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]);

    let mut header = Vec::with_capacity(13);
    header.extend_from_slice(&width.to_be_bytes());
    header.extend_from_slice(&height.to_be_bytes());
    // 位深 8、颜色类型 6（RGBA）、压缩 0、滤波 0、不隔行。
    header.extend_from_slice(&[8, 6, 0, 0, 0]);
    append_chunk(&mut png, b"IHDR", &header);

    // 每行前面补一个滤波类型 0（None）。
    let mut raw = Vec::with_capacity((width as usize * 4 + 1) * height as usize);
    for row in rgba.chunks_exact(width as usize * 4) {
        raw.push(0);
        raw.extend_from_slice(row);
    }

    append_chunk(&mut png, b"IDAT", &zlib_stored(&raw));
    append_chunk(&mut png, b"IEND", &[]);
    png
}

pub fn write_bgra(path: &Path, width: u32, height: u32, bgra: &[u8]) -> io::Result<()> {
    let mut file = File::create(path)?;
    file.write_all(&encode_bgra(width, height, bgra))?;
    file.flush()
}

fn append_chunk(output: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    output.extend_from_slice(&(data.len() as u32).to_be_bytes());
    output.extend_from_slice(kind);
    output.extend_from_slice(data);
    output.extend_from_slice(&crc32(kind, data).to_be_bytes());
}

fn zlib_stored(data: &[u8]) -> Vec<u8> {
    let mut out = vec![0x78, 0x01];
    let mut offset = 0usize;
    while offset < data.len() {
        let block = (data.len() - offset).min(65_535);
        let last = offset + block == data.len();
        out.push(if last { 1 } else { 0 });
        out.extend_from_slice(&(block as u16).to_le_bytes());
        out.extend_from_slice(&(!(block as u16)).to_le_bytes());
        out.extend_from_slice(&data[offset..offset + block]);
        offset += block;
    }

    out.extend_from_slice(&adler32(data).to_be_bytes());
    out
}

fn adler32(data: &[u8]) -> u32 {
    let mut a = 1u32;
    let mut b = 0u32;
    for byte in data {
        a = (a + *byte as u32) % 65_521;
        b = (b + a) % 65_521;
    }

    (b << 16) | a
}

fn crc32(kind: &[u8], data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for byte in kind.iter().chain(data.iter()) {
        crc ^= *byte as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }

    !crc
}

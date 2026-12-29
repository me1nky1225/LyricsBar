//! 加解密原语：BCrypt (AES-CBC / AES-ECB / MD5 / Random) + 纯 Rust Base64 / Hex / BigUint RSA。

use std::ffi::c_void;

use windows::core::PCWSTR;
use windows::Win32::Security::Cryptography::{
    BCryptCloseAlgorithmProvider, BCryptCreateHash, BCryptDecrypt, BCryptDestroyHash,
    BCryptDestroyKey, BCryptEncrypt, BCryptFinishHash, BCryptGenRandom, BCryptGenerateSymmetricKey,
    BCryptHashData, BCryptOpenAlgorithmProvider, BCryptSetProperty, BCRYPT_3DES_ALGORITHM,
    BCRYPT_AES_ALGORITHM, BCRYPT_ALG_HANDLE, BCRYPT_BLOCK_PADDING, BCRYPT_CHAINING_MODE,
    BCRYPT_CHAIN_MODE_CBC, BCRYPT_CHAIN_MODE_ECB, BCRYPT_FLAGS, BCRYPT_HASH_HANDLE,
    BCRYPT_KEY_HANDLE, BCRYPT_MD5_ALGORITHM, BCRYPT_OPEN_ALGORITHM_PROVIDER_FLAGS,
    BCRYPT_USE_SYSTEM_PREFERRED_RNG,
};

struct AlgGuard(BCRYPT_ALG_HANDLE);
impl Drop for AlgGuard {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = BCryptCloseAlgorithmProvider(self.0, 0);
            }
        }
    }
}

struct KeyGuard(BCRYPT_KEY_HANDLE);
impl Drop for KeyGuard {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = BCryptDestroyKey(self.0);
            }
        }
    }
}

struct HashGuard(BCRYPT_HASH_HANDLE);
impl Drop for HashGuard {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = BCryptDestroyHash(self.0);
            }
        }
    }
}

pub fn random_bytes(buf: &mut [u8]) -> Result<(), String> {
    unsafe {
        BCryptGenRandom(None, buf, BCRYPT_USE_SYSTEM_PREFERRED_RNG)
            .ok()
            .map_err(|e| format!("BCryptGenRandom failed: {e}"))
    }
}

pub fn md5(data: &[u8]) -> Result<[u8; 16], String> {
    let mut alg = BCRYPT_ALG_HANDLE::default();
    unsafe {
        BCryptOpenAlgorithmProvider(
            &mut alg,
            BCRYPT_MD5_ALGORITHM,
            PCWSTR::null(),
            BCRYPT_OPEN_ALGORITHM_PROVIDER_FLAGS(0),
        )
        .ok()
        .map_err(|e| format!("BCryptOpenAlgorithmProvider(MD5): {e}"))?;
    }
    let _alg_guard = AlgGuard(alg);

    let mut hash = BCRYPT_HASH_HANDLE::default();
    unsafe {
        BCryptCreateHash(alg, &mut hash, None, None, 0)
            .ok()
            .map_err(|e| format!("BCryptCreateHash(MD5): {e}"))?;
    }
    let _hash_guard = HashGuard(hash);

    unsafe {
        BCryptHashData(hash, data, 0)
            .ok()
            .map_err(|e| format!("BCryptHashData(MD5): {e}"))?;
    }

    let mut digest = [0u8; 16];
    unsafe {
        BCryptFinishHash(hash, &mut digest, 0)
            .ok()
            .map_err(|e| format!("BCryptFinishHash(MD5): {e}"))?;
    }
    Ok(digest)
}

pub fn aes_128_cbc_encrypt(plaintext: &[u8], key: &[u8; 16], iv: &[u8; 16]) -> Result<Vec<u8>, String> {
    aes_encrypt(plaintext, key, Some(*iv), BCRYPT_CHAIN_MODE_CBC)
}

pub fn aes_128_ecb_encrypt(plaintext: &[u8], key: &[u8; 16]) -> Result<Vec<u8>, String> {
    aes_encrypt(plaintext, key, None, BCRYPT_CHAIN_MODE_ECB)
}

/// 3DES-ECB 解密（无填充，用于 QQ QRC 解密）。
pub fn des3_ecb_decrypt(ciphertext: &[u8], key_bytes: &[u8; 24]) -> Result<Vec<u8>, String> {
    if ciphertext.is_empty() || ciphertext.len() % 8 != 0 {
        return Err("invalid 3DES ciphertext length".into());
    }
    let mut alg = BCRYPT_ALG_HANDLE::default();
    unsafe {
        BCryptOpenAlgorithmProvider(
            &mut alg,
            BCRYPT_3DES_ALGORITHM,
            PCWSTR::null(),
            BCRYPT_OPEN_ALGORITHM_PROVIDER_FLAGS(0),
        )
        .ok()
        .map_err(|e| format!("BCryptOpenAlgorithmProvider(3DES): {e}"))?;
    }
    let _alg_guard = AlgGuard(alg);

    let mode_utf16 = unsafe { pcwstr_bytes(BCRYPT_CHAIN_MODE_ECB) };
    unsafe {
        BCryptSetProperty(alg.into(), BCRYPT_CHAINING_MODE, mode_utf16, 0)
            .ok()
            .map_err(|e| format!("BCryptSetProperty(3DES ECB): {e}"))?;
    }

    let mut key = BCRYPT_KEY_HANDLE::default();
    unsafe {
        BCryptGenerateSymmetricKey(alg, &mut key, None, key_bytes, 0)
            .ok()
            .map_err(|e| format!("BCryptGenerateSymmetricKey(3DES): {e}"))?;
    }
    let _key_guard = KeyGuard(key);

    let mut out = vec![0u8; ciphertext.len()];
    let mut written = 0u32;
    unsafe {
        BCryptDecrypt(
            key,
            Some(ciphertext),
            None,
            None,
            Some(&mut out),
            &mut written,
            BCRYPT_FLAGS(0),
        )
        .ok()
        .map_err(|e| format!("BCryptDecrypt(3DES): {e}"))?;
    }
    out.truncate(written as usize);
    Ok(out)
}

pub fn hex_decode(hex: &str) -> Result<Vec<u8>, String> {
    let trimmed = hex.trim();
    if trimmed.len() % 2 != 0 {
        return Err("odd hex length".into());
    }
    let mut out = Vec::with_capacity(trimmed.len() / 2);
    let bytes = trimmed.as_bytes();
    for pair in bytes.chunks_exact(2) {
        let hi = hex_nibble_checked(pair[0]).ok_or("invalid hex char")?;
        let lo = hex_nibble_checked(pair[1]).ok_or("invalid hex char")?;
        out.push((hi << 4) | lo);
    }
    Ok(out)
}

fn hex_nibble_checked(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

pub fn base64_decode(input: &str) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(input.len() * 3 / 4);
    let mut buf = [0u8; 4];
    let mut count = 0usize;
    let mut pad = 0usize;

    for &b in input.as_bytes() {
        if b.is_ascii_whitespace() {
            continue;
        }
        let val = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => {
                pad += 1;
                0
            }
            _ => return Err("invalid base64 char".into()),
        };
        buf[count] = val;
        count += 1;
        if count == 4 {
            let triple = ((buf[0] as u32) << 18)
                | ((buf[1] as u32) << 12)
                | ((buf[2] as u32) << 6)
                | (buf[3] as u32);
            out.push(((triple >> 16) & 0xFF) as u8);
            if pad < 2 {
                out.push(((triple >> 8) & 0xFF) as u8);
            }
            if pad < 1 {
                out.push((triple & 0xFF) as u8);
            }
            count = 0;
            pad = 0;
        }
    }
    Ok(out)
}

fn aes_encrypt(
    plaintext: &[u8],
    key_bytes: &[u8; 16],
    mut iv: Option<[u8; 16]>,
    mode: PCWSTR,
) -> Result<Vec<u8>, String> {
    let mut alg = BCRYPT_ALG_HANDLE::default();
    unsafe {
        BCryptOpenAlgorithmProvider(
            &mut alg,
            BCRYPT_AES_ALGORITHM,
            PCWSTR::null(),
            BCRYPT_OPEN_ALGORITHM_PROVIDER_FLAGS(0),
        )
        .ok()
        .map_err(|e| format!("BCryptOpenAlgorithmProvider(AES): {e}"))?;
    }
    let _alg_guard = AlgGuard(alg);

    let mode_utf16 = unsafe { pcwstr_bytes(mode) };
    unsafe {
        BCryptSetProperty(alg.into(), BCRYPT_CHAINING_MODE, mode_utf16, 0)
            .ok()
            .map_err(|e| format!("BCryptSetProperty(CHAINING_MODE): {e}"))?;
    }

    let mut key = BCRYPT_KEY_HANDLE::default();
    unsafe {
        BCryptGenerateSymmetricKey(alg, &mut key, None, key_bytes, 0)
            .ok()
            .map_err(|e| format!("BCryptGenerateSymmetricKey: {e}"))?;
    }
    let _key_guard = KeyGuard(key);

    let mut out_len = 0u32;
    let iv_slice = iv.as_mut().map(|b| &mut b[..]);
    unsafe {
        BCryptEncrypt(
            key,
            Some(plaintext),
            None,
            None,
            None,
            &mut out_len,
            BCRYPT_BLOCK_PADDING,
        )
        .ok()
        .map_err(|e| format!("BCryptEncrypt(size): {e}"))?;
    }

    let mut out = vec![0u8; out_len as usize];
    let mut written = 0u32;
    unsafe {
        BCryptEncrypt(
            key,
            Some(plaintext),
            None,
            iv_slice,
            Some(&mut out),
            &mut written,
            BCRYPT_BLOCK_PADDING,
        )
        .ok()
        .map_err(|e| format!("BCryptEncrypt: {e}"))?;
    }
    out.truncate(written as usize);
    Ok(out)
}

unsafe fn pcwstr_bytes(p: PCWSTR) -> &'static [u8] {
    let mut len = 0usize;
    while *p.0.add(len) != 0 {
        len += 1;
    }
    std::slice::from_raw_parts(p.0 as *const u8, (len + 1) * 2)
}

pub fn hex_lower(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(DIGITS[(b >> 4) as usize] as char);
        out.push(DIGITS[(b & 0x0F) as usize] as char);
    }
    out
}

pub fn hex_upper(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(DIGITS[(b >> 4) as usize] as char);
        out.push(DIGITS[(b & 0x0F) as usize] as char);
    }
    out
}

pub fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3F) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((triple >> 6) & 0x3F) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(triple & 0x3F) as usize] as char
        } else {
            '='
        });
    }
    out
}

/// 纯 Rust 无填充 RSA `base^exp mod modulus`（大端字节序），用于网易云 weapi `encSecKey`。
pub fn rsa_nopad_hex(base_be: &[u8], exp_val: u64, modulus_hex: &str, out_hex_len: usize) -> String {
    let base = BigUInt::from_be_bytes(base_be);
    let modulus = BigUInt::from_hex(modulus_hex);
    let result = base.mod_pow_u64(exp_val, &modulus);
    let mut hex = result.to_hex_lower();
    if hex.len() < out_hex_len {
        let mut padded = "0".repeat(out_hex_len - hex.len());
        padded.push_str(&hex);
        hex = padded;
    }
    hex
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct BigUInt {
    /// 小端 32-bit limb，便于用 u64 做无溢出乘加与位移。
    limbs: Vec<u32>,
}

impl BigUInt {
    fn zero() -> Self {
        Self { limbs: Vec::new() }
    }

    fn one() -> Self {
        Self { limbs: vec![1] }
    }

    fn trim(&mut self) {
        while self.limbs.last() == Some(&0) {
            self.limbs.pop();
        }
    }

    fn from_be_bytes(bytes: &[u8]) -> Self {
        let mut limbs = Vec::new();
        let mut i = bytes.len();
        while i > 0 {
            let start = i.saturating_sub(4);
            let mut word = 0u32;
            for &b in &bytes[start..i] {
                word = (word << 8) | b as u32;
            }
            limbs.push(word);
            i = start;
        }
        let mut v = Self { limbs };
        v.trim();
        v
    }

    fn from_hex(hex: &str) -> Self {
        let hex = hex.trim();
        let mut bytes = Vec::with_capacity(hex.len().div_ceil(2));
        let chars: Vec<u8> = hex.bytes().collect();
        let mut idx = 0;
        if chars.len() % 2 == 1 {
            bytes.push(hex_nibble(chars[0]));
            idx = 1;
        }
        while idx + 1 < chars.len() {
            bytes.push((hex_nibble(chars[idx]) << 4) | hex_nibble(chars[idx + 1]));
            idx += 2;
        }
        Self::from_be_bytes(&bytes)
    }

    fn to_hex_lower(&self) -> String {
        if self.limbs.is_empty() {
            return "0".to_string();
        }
        let mut out = String::with_capacity(self.limbs.len() * 8);
        for (idx, &limb) in self.limbs.iter().rev().enumerate() {
            if idx == 0 {
                out.push_str(&format!("{limb:x}"));
            } else {
                out.push_str(&format!("{limb:08x}"));
            }
        }
        out
    }

    fn bit_len(&self) -> usize {
        if let Some(&top) = self.limbs.last() {
            (self.limbs.len() - 1) * 32 + (32 - top.leading_zeros() as usize)
        } else {
            0
        }
    }

    fn bit(&self, idx: usize) -> bool {
        let limb = idx / 32;
        if limb >= self.limbs.len() {
            return false;
        }
        ((self.limbs[limb] >> (idx % 32)) & 1) != 0
    }

    fn cmp_val(&self, other: &Self) -> std::cmp::Ordering {
        if self.limbs.len() != other.limbs.len() {
            return self.limbs.len().cmp(&other.limbs.len());
        }
        for (&a, &b) in self.limbs.iter().rev().zip(other.limbs.iter().rev()) {
            if a != b {
                return a.cmp(&b);
            }
        }
        std::cmp::Ordering::Equal
    }

    fn sub_assign(&mut self, other: &Self) {
        let mut borrow: i64 = 0;
        for i in 0..self.limbs.len() {
            let a = self.limbs[i] as i64;
            let b = *other.limbs.get(i).unwrap_or(&0) as i64;
            let mut diff = a - b - borrow;
            if diff < 0 {
                diff += 1i64 << 32;
                borrow = 1;
            } else {
                borrow = 0;
            }
            self.limbs[i] = diff as u32;
        }
        self.trim();
    }

    fn shl1_add_bit(&mut self, bit: bool) {
        let mut carry = if bit { 1u32 } else { 0u32 };
        for limb in &mut self.limbs {
            let next_carry = *limb >> 31;
            *limb = (*limb << 1) | carry;
            carry = next_carry;
        }
        if carry != 0 {
            self.limbs.push(carry);
        }
        self.trim();
    }

    fn rem(&self, modulus: &Self) -> Self {
        if self.cmp_val(modulus) == std::cmp::Ordering::Less {
            return self.clone();
        }
        let mut r = Self::zero();
        let bits = self.bit_len();
        for i in (0..bits).rev() {
            r.shl1_add_bit(self.bit(i));
            if r.cmp_val(modulus) != std::cmp::Ordering::Less {
                r.sub_assign(modulus);
            }
        }
        r
    }

    fn mul(&self, other: &Self) -> Self {
        if self.limbs.is_empty() || other.limbs.is_empty() {
            return Self::zero();
        }
        let mut out = vec![0u32; self.limbs.len() + other.limbs.len()];
        for (i, &a) in self.limbs.iter().enumerate() {
            let mut carry: u64 = 0;
            for (j, &b) in other.limbs.iter().enumerate() {
                let sum = out[i + j] as u64 + (a as u64) * (b as u64) + carry;
                out[i + j] = sum as u32;
                carry = sum >> 32;
            }
            out[i + other.limbs.len()] += carry as u32;
        }
        let mut v = Self { limbs: out };
        v.trim();
        v
    }

    fn mul_mod(&self, other: &Self, modulus: &Self) -> Self {
        self.mul(other).rem(modulus)
    }

    fn mod_pow_u64(&self, mut exp: u64, modulus: &Self) -> Self {
        let mut result = Self::one();
        let mut base = self.rem(modulus);
        while exp > 0 {
            if exp & 1 == 1 {
                result = result.mul_mod(&base, modulus);
            }
            exp >>= 1;
            if exp > 0 {
                base = base.mul_mod(&base, modulus);
            }
        }
        result
    }
}

fn hex_nibble(b: u8) -> u8 {
    match b {
        b'0'..=b'9' => b - b'0',
        b'a'..=b'f' => b - b'a' + 10,
        b'A'..=b'F' => b - b'A' + 10,
        _ => 0,
    }
}

pub fn url_encode(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.as_bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(*byte as char);
            }
            _ => {
                out.push('%');
                const HEX: &[u8; 16] = b"0123456789ABCDEF";
                out.push(HEX[(byte >> 4) as usize] as char);
                out.push(HEX[(byte & 0x0F) as usize] as char);
            }
        }
    }
    out
}

/// 防止 `c_void` 未用警告。
#[allow(dead_code)]
const _PTR_SIZE: usize = std::mem::size_of::<*const c_void>();

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn md5_known_vector() {
        let digest = md5(b"abc").unwrap();
        assert_eq!(hex_lower(&digest), "900150983cd24fb0d6963f7d28e17f72");
    }

    #[test]
    fn rsa_modpow_known_small() {
        // 3^5 mod 7 = 243 mod 7 = 5
        assert_eq!(rsa_nopad_hex(&[3], 5, "07", 2), "05");
    }

    #[test]
    fn aes_ecb_and_cbc_encrypt_nonempty() {
        let key = b"e82ckenh8dichen8";
        let ecb = aes_128_ecb_encrypt(b"hello world", key).unwrap();
        assert_eq!(ecb.len(), 16);
        let iv = b"0102030405060708";
        let cbc = aes_128_cbc_encrypt(b"hello world", key, iv).unwrap();
        assert_eq!(cbc.len(), 16);
        assert_ne!(ecb, cbc);
    }
}

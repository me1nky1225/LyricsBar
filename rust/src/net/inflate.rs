//! 纯 Rust RFC 1950 (zlib) + RFC 1951 (DEFLATE) 解压器，供 QQ QRC 与酷狗 KRC 解密使用，零额外依赖。

const MAX_OUTPUT_BYTES: usize = 4 * 1024 * 1024;

/// 解压 zlib 流（2 字节头 + DEFLATE 荷载，容忍尾部 Adler-32 校验）。
pub fn zlib_decompress(input: &[u8]) -> Result<Vec<u8>, String> {
    if input.len() < 2 {
        return Err("zlib data too short".into());
    }
    let cmf = input[0];
    let flg = input[1];
    if (cmf & 0x0F) != 8 {
        return Err("unsupported zlib compression method".into());
    }
    if ((cmf as u16) * 256 + (flg as u16)) % 31 != 0 {
        return Err("invalid zlib header check".into());
    }
    let mut offset = 2usize;
    if (flg & 0x20) != 0 {
        // FDICT
        if input.len() < 6 {
            return Err("zlib FDICT truncated".into());
        }
        offset = 6;
    }
    deflate_decompress(&input[offset..])
}

/// 解压原始 DEFLATE 流（RFC 1951）。
pub fn deflate_decompress(input: &[u8]) -> Result<Vec<u8>, String> {
    let mut reader = BitReader::new(input);
    let mut out = Vec::new();

    loop {
        let bfinal = reader.read_bits(1)?;
        let btype = reader.read_bits(2)?;
        match btype {
            0 => {
                reader.align_to_byte();
                let len = reader.read_u16_le()? as usize;
                let nlen = reader.read_u16_le()? as usize;
                if len ^ 0xFFFF != nlen {
                    return Err("invalid stored block length".into());
                }
                let slice = reader.read_bytes(len)?;
                if out.len() + slice.len() > MAX_OUTPUT_BYTES {
                    return Err("inflate output exceeds limit".into());
                }
                out.extend_from_slice(slice);
            }
            1 => {
                let (lit_tree, dist_tree) = fixed_trees();
                decode_huffman_block(&mut reader, &lit_tree, &dist_tree, &mut out)?;
            }
            2 => {
                let (lit_tree, dist_tree) = read_dynamic_trees(&mut reader)?;
                decode_huffman_block(&mut reader, &lit_tree, &dist_tree, &mut out)?;
            }
            _ => return Err("invalid deflate block type".into()),
        }
        if bfinal == 1 {
            break;
        }
    }

    Ok(out)
}

struct BitReader<'a> {
    data: &'a [u8],
    byte_pos: usize,
    bit_buf: u32,
    bit_cnt: u8,
}

impl<'a> BitReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            byte_pos: 0,
            bit_buf: 0,
            bit_cnt: 0,
        }
    }

    fn ensure(&mut self, n: u8) -> Result<(), String> {
        while self.bit_cnt < n {
            if self.byte_pos >= self.data.len() {
                return Err("unexpected end of deflate stream".into());
            }
            self.bit_buf |= (self.data[self.byte_pos] as u32) << self.bit_cnt;
            self.byte_pos += 1;
            self.bit_cnt += 8;
        }
        Ok(())
    }

    fn read_bits(&mut self, n: u8) -> Result<u32, String> {
        if n == 0 {
            return Ok(0);
        }
        self.ensure(n)?;
        let val = self.bit_buf & ((1u32 << n) - 1);
        self.bit_buf >>= n;
        self.bit_cnt -= n;
        Ok(val)
    }

    fn align_to_byte(&mut self) {
        let drop = self.bit_cnt % 8;
        self.bit_buf >>= drop;
        self.bit_cnt -= drop;
        // Rewind whole bytes still sitting in bit_buf.
        let whole_bytes = (self.bit_cnt / 8) as usize;
        self.byte_pos -= whole_bytes;
        self.bit_buf = 0;
        self.bit_cnt = 0;
    }

    fn read_u16_le(&mut self) -> Result<u16, String> {
        let b = self.read_bytes(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }

    fn read_bytes(&mut self, len: usize) -> Result<&'a [u8], String> {
        if self.byte_pos + len > self.data.len() {
            return Err("unexpected end of stored block".into());
        }
        let slice = &self.data[self.byte_pos..self.byte_pos + len];
        self.byte_pos += len;
        Ok(slice)
    }
}

struct HuffTree {
    counts: [u16; 16],
    symbols: Vec<u16>,
}

impl HuffTree {
    fn from_lengths(lengths: &[u8]) -> Result<Self, String> {
        let mut counts = [0u16; 16];
        for &len in lengths {
            if len as usize > 15 {
                return Err("huffman code length > 15".into());
            }
            if len > 0 {
                counts[len as usize] += 1;
            }
        }

        let mut offsets = [0u16; 16];
        let mut total = 0u16;
        for bits in 1..=15 {
            offsets[bits] = total;
            total += counts[bits];
        }

        let mut symbols = vec![0u16; total as usize];
        for (sym, &len) in lengths.iter().enumerate() {
            if len > 0 {
                let idx = offsets[len as usize] as usize;
                offsets[len as usize] += 1;
                symbols[idx] = sym as u16;
            }
        }

        Ok(Self { counts, symbols })
    }

    fn decode(&self, reader: &mut BitReader<'_>) -> Result<u16, String> {
        let mut code = 0i32;
        let mut first = 0i32;
        let mut index = 0i32;
        for len in 1..=15 {
            code |= reader.read_bits(1)? as i32;
            let count = self.counts[len] as i32;
            if code - count < first {
                let sym_idx = (index + (code - first)) as usize;
                return self
                    .symbols
                    .get(sym_idx)
                    .copied()
                    .ok_or_else(|| "invalid huffman symbol".to_string());
            }
            index += count;
            first = (first + count) << 1;
            code <<= 1;
        }
        Err("invalid huffman code".into())
    }
}

fn fixed_trees() -> (HuffTree, HuffTree) {
    let mut lit_lengths = [0u8; 288];
    lit_lengths[0..144].fill(8);
    lit_lengths[144..256].fill(9);
    lit_lengths[256..280].fill(7);
    lit_lengths[280..288].fill(8);
    let dist_lengths = [5u8; 32];
    (
        HuffTree::from_lengths(&lit_lengths).unwrap(),
        HuffTree::from_lengths(&dist_lengths).unwrap(),
    )
}

fn read_dynamic_trees(reader: &mut BitReader<'_>) -> Result<(HuffTree, HuffTree), String> {
    const ORDER: [usize; 19] = [
        16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
    ];
    let hlit = reader.read_bits(5)? as usize + 257;
    let hdist = reader.read_bits(5)? as usize + 1;
    let hclen = reader.read_bits(4)? as usize + 4;
    if hlit > 286 || hdist > 30 {
        return Err("invalid dynamic huffman header".into());
    }

    let mut cl_lengths = [0u8; 19];
    for i in 0..hclen {
        cl_lengths[ORDER[i]] = reader.read_bits(3)? as u8;
    }
    let cl_tree = HuffTree::from_lengths(&cl_lengths)?;

    let total = hlit + hdist;
    let mut lengths = Vec::with_capacity(total);
    while lengths.len() < total {
        let sym = cl_tree.decode(reader)? as usize;
        match sym {
            0..=15 => lengths.push(sym as u8),
            16 => {
                let prev = *lengths.last().ok_or("repeat with no previous length")?;
                let rep = reader.read_bits(2)? as usize + 3;
                for _ in 0..rep {
                    lengths.push(prev);
                }
            }
            17 => {
                let rep = reader.read_bits(3)? as usize + 3;
                lengths.resize(lengths.len() + rep, 0);
            }
            18 => {
                let rep = reader.read_bits(7)? as usize + 11;
                lengths.resize(lengths.len() + rep, 0);
            }
            _ => return Err("invalid code length symbol".into()),
        }
    }
    if lengths.len() != total {
        return Err("code lengths overshoot".into());
    }

    let lit_tree = HuffTree::from_lengths(&lengths[..hlit])?;
    let dist_tree = HuffTree::from_lengths(&lengths[hlit..])?;
    Ok((lit_tree, dist_tree))
}

fn decode_huffman_block(
    reader: &mut BitReader<'_>,
    lit_tree: &HuffTree,
    dist_tree: &HuffTree,
    out: &mut Vec<u8>,
) -> Result<(), String> {
    const LEN_BASE: [u16; 29] = [
        3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115,
        131, 163, 195, 227, 258,
    ];
    const LEN_EXTRA: [u8; 29] = [
        0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
    ];
    const DIST_BASE: [u16; 30] = [
        1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
        2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
    ];
    const DIST_EXTRA: [u8; 30] = [
        0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12,
        13, 13,
    ];

    loop {
        let sym = lit_tree.decode(reader)?;
        match sym {
            0..=255 => {
                if out.len() + 1 > MAX_OUTPUT_BYTES {
                    return Err("inflate output exceeds limit".into());
                }
                out.push(sym as u8);
            }
            256 => return Ok(()),
            257..=285 => {
                let idx = (sym - 257) as usize;
                let length = LEN_BASE[idx] as usize + reader.read_bits(LEN_EXTRA[idx])? as usize;
                let dist_sym = dist_tree.decode(reader)? as usize;
                if dist_sym >= 30 {
                    return Err("invalid distance symbol".into());
                }
                let distance =
                    DIST_BASE[dist_sym] as usize + reader.read_bits(DIST_EXTRA[dist_sym])? as usize;
                if distance == 0 || distance > out.len() {
                    return Err("invalid backreference distance".into());
                }
                if out.len() + length > MAX_OUTPUT_BYTES {
                    return Err("inflate output exceeds limit".into());
                }
                for _ in 0..length {
                    let b = out[out.len() - distance];
                    out.push(b);
                }
            }
            _ => return Err("invalid literal/length symbol".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decompresses_known_zlib_payload() {
        // zlib("hello world") produced by standard deflate: 78 9c cb 48 cd c9 c9 57 28 cf 2f ca 49 01 00 1a 0b 04 5d
        let payload = [
            0x78, 0x9c, 0xcb, 0x48, 0xcd, 0xc9, 0xc9, 0x57, 0x28, 0xcf, 0x2f, 0xca, 0x49, 0x01,
            0x00, 0x1a, 0x0b, 0x04, 0x5d,
        ];
        let decoded = zlib_decompress(&payload).unwrap();
        assert_eq!(decoded, b"hello world");
    }
}

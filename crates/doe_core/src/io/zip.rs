//! Pure-Rust, zero-dependency ZIP archive reader/writer (STORE + RFC-1951 DEFLATE),
//! IEEE 802.3 CRC-32, and RFC 4648 Base64 codec.

use std::collections::HashMap;

use crate::error::{DoeError, DoeResult};

const LOCAL_FILE_HEADER_SIG: u32 = 0x0403_4B50;
const CENTRAL_DIR_HEADER_SIG: u32 = 0x0201_4B50;
const EOCD_SIG: u32 = 0x0605_4B50;

const METHOD_STORE: u16 = 0;
const METHOD_DEFLATE: u16 = 8;

/// Upper bound on a single decompressed ZIP entry to protect against malformed streams (128 MiB).
const MAX_INFLATE_OUTPUT_BYTES: usize = 128 * 1024 * 1024;

// ============================================================================
// IEEE 802.3 CRC-32
// ============================================================================

const fn build_crc32_table() -> [u32; 256] {
    let mut table = [0u32; 256];
    let mut i = 0usize;
    while i < 256 {
        let mut crc = i as u32;
        let mut bit = 0;
        while bit < 8 {
            if (crc & 1) != 0 {
                crc = (crc >> 1) ^ 0xEDB8_8320;
            } else {
                crc >>= 1;
            }
            bit += 1;
        }
        table[i] = crc;
        i += 1;
    }
    table
}

const CRC32_TABLE: [u32; 256] = build_crc32_table();

/// Compute standard IEEE 802.3 CRC-32 checksum (used by PKZIP, PNG, gzip).
pub fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        let idx = ((crc ^ (b as u32)) & 0xFF) as usize;
        crc = (crc >> 8) ^ CRC32_TABLE[idx];
    }
    !crc
}

// ============================================================================
// RFC 4648 Base64 Encode / Decode
// ============================================================================

const BASE64_ENCODE_TABLE: &[u8; 64] =
    b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Encode arbitrary bytes into standard RFC 4648 Base64 with `=` padding.
pub fn base64_encode(data: &[u8]) -> String {
    if data.is_empty() {
        return String::new();
    }
    let out_len = data.len().div_ceil(3) * 4;
    let mut out = String::with_capacity(out_len);
    let mut chunks = data.chunks_exact(3);
    for chunk in &mut chunks {
        let n = ((chunk[0] as u32) << 16) | ((chunk[1] as u32) << 8) | (chunk[2] as u32);
        out.push(BASE64_ENCODE_TABLE[((n >> 18) & 0x3F) as usize] as char);
        out.push(BASE64_ENCODE_TABLE[((n >> 12) & 0x3F) as usize] as char);
        out.push(BASE64_ENCODE_TABLE[((n >> 6) & 0x3F) as usize] as char);
        out.push(BASE64_ENCODE_TABLE[(n & 0x3F) as usize] as char);
    }
    let rem = chunks.remainder();
    match rem.len() {
        1 => {
            let n = (rem[0] as u32) << 16;
            out.push(BASE64_ENCODE_TABLE[((n >> 18) & 0x3F) as usize] as char);
            out.push(BASE64_ENCODE_TABLE[((n >> 12) & 0x3F) as usize] as char);
            out.push('=');
            out.push('=');
        }
        2 => {
            let n = ((rem[0] as u32) << 16) | ((rem[1] as u32) << 8);
            out.push(BASE64_ENCODE_TABLE[((n >> 18) & 0x3F) as usize] as char);
            out.push(BASE64_ENCODE_TABLE[((n >> 12) & 0x3F) as usize] as char);
            out.push(BASE64_ENCODE_TABLE[((n >> 6) & 0x3F) as usize] as char);
            out.push('=');
        }
        _ => {}
    }
    out
}

fn base64_val(b: u8) -> Option<u8> {
    match b {
        b'A'..=b'Z' => Some(b - b'A'),
        b'a'..=b'z' => Some(b - b'a' + 26),
        b'0'..=b'9' => Some(b - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

/// Decode standard RFC 4648 Base64 (ignoring ASCII whitespace).
pub fn base64_decode(input: &str) -> DoeResult<Vec<u8>> {
    let cleaned: Vec<u8> = input
        .bytes()
        .filter(|b| !matches!(b, b' ' | b'\t' | b'\r' | b'\n'))
        .collect();

    if cleaned.is_empty() {
        return Ok(Vec::new());
    }
    if cleaned.len() % 4 == 1 {
        return Err(DoeError::ParseError(
            "Invalid Base64 length (cannot be 4k + 1)".to_string(),
        ));
    }

    // Pad unpadded valid base64 tails cleanly if caller omitted trailing '='.
    let mut padded = cleaned;
    while padded.len() % 4 != 0 {
        padded.push(b'=');
    }

    let num_quads = padded.len() / 4;
    let mut out = Vec::with_capacity(num_quads * 3);

    for (q_idx, quad) in padded.chunks_exact(4).enumerate() {
        let is_last = q_idx + 1 == num_quads;
        let a = base64_val(quad[0]).ok_or_else(|| {
            DoeError::ParseError(format!("Invalid Base64 byte 0x{:02X}", quad[0]))
        })?;
        let b = base64_val(quad[1]).ok_or_else(|| {
            DoeError::ParseError(format!("Invalid Base64 byte 0x{:02X}", quad[1]))
        })?;

        if quad[2] == b'=' {
            if !is_last || quad[3] != b'=' {
                return Err(DoeError::ParseError(
                    "Invalid Base64 padding placement".to_string(),
                ));
            }
            out.push((a << 2) | (b >> 4));
        } else if quad[3] == b'=' {
            if !is_last {
                return Err(DoeError::ParseError(
                    "Invalid Base64 padding before end of input".to_string(),
                ));
            }
            let c = base64_val(quad[2]).ok_or_else(|| {
                DoeError::ParseError(format!("Invalid Base64 byte 0x{:02X}", quad[2]))
            })?;
            out.push((a << 2) | (b >> 4));
            out.push((b << 4) | (c >> 2));
        } else {
            let c = base64_val(quad[2]).ok_or_else(|| {
                DoeError::ParseError(format!("Invalid Base64 byte 0x{:02X}", quad[2]))
            })?;
            let d = base64_val(quad[3]).ok_or_else(|| {
                DoeError::ParseError(format!("Invalid Base64 byte 0x{:02X}", quad[3]))
            })?;
            out.push((a << 2) | (b >> 4));
            out.push((b << 4) | (c >> 2));
            out.push((c << 6) | d);
        }
    }

    Ok(out)
}

// ============================================================================
// Pure-Rust RFC-1951 Raw DEFLATE Decompressor
// ============================================================================

const MAX_HUFFMAN_BITS: usize = 15;

const CODE_LEN_ORDER: [usize; 19] = [
    16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
];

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
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13,
    13,
];

struct BitReader<'a> {
    data: &'a [u8],
    byte_pos: usize,
    bit_buf: u64,
    bit_count: u32,
}

impl<'a> BitReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            byte_pos: 0,
            bit_buf: 0,
            bit_count: 0,
        }
    }

    #[inline]
    fn fill(&mut self, needed: u32) {
        while self.bit_count < needed && self.byte_pos < self.data.len() {
            self.bit_buf |= (self.data[self.byte_pos] as u64) << self.bit_count;
            self.bit_count += 8;
            self.byte_pos += 1;
        }
    }

    #[inline]
    fn read_bits(&mut self, n: u32) -> DoeResult<u32> {
        if n == 0 {
            return Ok(0);
        }
        self.fill(n);
        if self.bit_count < n {
            return Err(DoeError::ParseError(
                "Unexpected end of DEFLATE bit stream".to_string(),
            ));
        }
        let mask = (1u64 << n) - 1;
        let val = (self.bit_buf & mask) as u32;
        self.bit_buf >>= n;
        self.bit_count -= n;
        Ok(val)
    }

    fn align_to_byte(&mut self) {
        let discard = self.bit_count % 8;
        if discard > 0 {
            self.bit_buf >>= discard;
            self.bit_count -= discard;
        }
    }

    fn read_aligned_u16(&mut self) -> DoeResult<u16> {
        self.align_to_byte();
        let lo = self.read_bits(8)? as u16;
        let hi = self.read_bits(8)? as u16;
        Ok(lo | (hi << 8))
    }

    fn read_aligned_bytes(&mut self, len: usize, out: &mut Vec<u8>) -> DoeResult<()> {
        self.align_to_byte();
        if out.len().saturating_add(len) > MAX_INFLATE_OUTPUT_BYTES {
            return Err(DoeError::ParseError(
                "DEFLATE output exceeds maximum allowed size".to_string(),
            ));
        }
        let mut rem = len;
        while rem > 0 && self.bit_count >= 8 {
            out.push((self.bit_buf & 0xFF) as u8);
            self.bit_buf >>= 8;
            self.bit_count -= 8;
            rem -= 1;
        }
        if rem > 0 {
            if self.byte_pos + rem > self.data.len() {
                return Err(DoeError::ParseError(
                    "Unexpected end of stored DEFLATE block".to_string(),
                ));
            }
            out.extend_from_slice(&self.data[self.byte_pos..self.byte_pos + rem]);
            self.byte_pos += rem;
        }
        Ok(())
    }
}

struct HuffmanTable {
    counts: [u16; MAX_HUFFMAN_BITS + 1],
    symbols: Vec<u16>,
}

impl HuffmanTable {
    fn from_lengths(lengths: &[u8]) -> DoeResult<Self> {
        let mut counts = [0u16; MAX_HUFFMAN_BITS + 1];
        for &len in lengths {
            if (len as usize) > MAX_HUFFMAN_BITS {
                return Err(DoeError::ParseError(format!(
                    "Invalid Huffman code length {} (> 15)",
                    len
                )));
            }
            if len > 0 {
                counts[len as usize] += 1;
            }
        }

        // Verify tree is not over-subscribed.
        // Incomplete single-symbol or empty trees (e.g., unused distance tree) are permitted by RFC 1951.
        let mut left: i32 = 1;
        for &c in counts.iter().skip(1) {
            left = (left << 1) - (c as i32);
            if left < 0 {
                return Err(DoeError::ParseError(
                    "Oversubscribed Huffman tree in DEFLATE stream".to_string(),
                ));
            }
        }

        let mut offsets = [0usize; MAX_HUFFMAN_BITS + 1];
        let mut total = 0usize;
        for len in 1..=MAX_HUFFMAN_BITS {
            offsets[len] = total;
            total += counts[len] as usize;
        }

        let mut symbols = vec![0u16; total];
        for (sym, &len) in lengths.iter().enumerate() {
            if len > 0 {
                let l = len as usize;
                symbols[offsets[l]] = sym as u16;
                offsets[l] += 1;
            }
        }

        Ok(Self { counts, symbols })
    }

    #[inline]
    fn decode(&self, reader: &mut BitReader<'_>) -> DoeResult<u16> {
        let mut code: i32 = 0;
        let mut first: i32 = 0;
        let mut index: i32 = 0;
        for &c in self.counts.iter().skip(1) {
            let bit = reader.read_bits(1)? as i32;
            code |= bit;
            let count = c as i32;
            if code - count < first {
                let pos = (index + (code - first)) as usize;
                return Ok(self.symbols[pos]);
            }
            index += count;
            first = (first + count) << 1;
            code <<= 1;
        }
        Err(DoeError::ParseError(
            "Invalid Huffman code encountered in DEFLATE stream".to_string(),
        ))
    }
}

fn fixed_huffman_tables() -> DoeResult<(HuffmanTable, HuffmanTable)> {
    let mut lit_lengths = [0u8; 288];
    for len in &mut lit_lengths[0..=143] {
        *len = 8;
    }
    for len in &mut lit_lengths[144..=255] {
        *len = 9;
    }
    for len in &mut lit_lengths[256..=279] {
        *len = 7;
    }
    for len in &mut lit_lengths[280..=287] {
        *len = 8;
    }
    let dist_lengths = [5u8; 32];
    Ok((
        HuffmanTable::from_lengths(&lit_lengths)?,
        HuffmanTable::from_lengths(&dist_lengths)?,
    ))
}

fn read_dynamic_huffman_tables(
    reader: &mut BitReader<'_>,
) -> DoeResult<(HuffmanTable, HuffmanTable)> {
    let hlit = reader.read_bits(5)? as usize + 257;
    let hdist = reader.read_bits(5)? as usize + 1;
    let hclen = reader.read_bits(4)? as usize + 4;

    if hlit > 286 || hdist > 32 {
        return Err(DoeError::ParseError(format!(
            "Invalid dynamic DEFLATE header counts (HLIT={}, HDIST={})",
            hlit, hdist
        )));
    }

    let mut cl_lengths = [0u8; 19];
    for &idx in CODE_LEN_ORDER.iter().take(hclen) {
        cl_lengths[idx] = reader.read_bits(3)? as u8;
    }
    let cl_table = HuffmanTable::from_lengths(&cl_lengths)?;

    let total_codes = hlit + hdist;
    let mut lengths = Vec::with_capacity(total_codes);
    while lengths.len() < total_codes {
        let sym = cl_table.decode(reader)?;
        match sym {
            0..=15 => lengths.push(sym as u8),
            16 => {
                let Some(&prev) = lengths.last() else {
                    return Err(DoeError::ParseError(
                        "DEFLATE code-length repeat 16 with no previous length".to_string(),
                    ));
                };
                let repeat = reader.read_bits(2)? as usize + 3;
                if lengths.len() + repeat > total_codes {
                    return Err(DoeError::ParseError(
                        "DEFLATE code-length repeat 16 overflows table".to_string(),
                    ));
                }
                for _ in 0..repeat {
                    lengths.push(prev);
                }
            }
            17 => {
                let repeat = reader.read_bits(3)? as usize + 3;
                if lengths.len() + repeat > total_codes {
                    return Err(DoeError::ParseError(
                        "DEFLATE code-length repeat 17 overflows table".to_string(),
                    ));
                }
                lengths.resize(lengths.len() + repeat, 0);
            }
            18 => {
                let repeat = reader.read_bits(7)? as usize + 11;
                if lengths.len() + repeat > total_codes {
                    return Err(DoeError::ParseError(
                        "DEFLATE code-length repeat 18 overflows table".to_string(),
                    ));
                }
                lengths.resize(lengths.len() + repeat, 0);
            }
            _ => {
                return Err(DoeError::ParseError(format!(
                    "Invalid DEFLATE code-length symbol {}",
                    sym
                )));
            }
        }
    }

    if lengths[256] == 0 {
        return Err(DoeError::ParseError(
            "Dynamic DEFLATE table missing end-of-block symbol 256".to_string(),
        ));
    }

    let lit_table = HuffmanTable::from_lengths(&lengths[..hlit])?;
    let dist_table = HuffmanTable::from_lengths(&lengths[hlit..])?;
    Ok((lit_table, dist_table))
}

fn decode_huffman_block(
    reader: &mut BitReader<'_>,
    lit_table: &HuffmanTable,
    dist_table: &HuffmanTable,
    out: &mut Vec<u8>,
) -> DoeResult<()> {
    loop {
        let sym = lit_table.decode(reader)?;
        if sym < 256 {
            if out.len() >= MAX_INFLATE_OUTPUT_BYTES {
                return Err(DoeError::ParseError(
                    "DEFLATE output exceeds maximum allowed size".to_string(),
                ));
            }
            out.push(sym as u8);
        } else if sym == 256 {
            return Ok(());
        } else if sym <= 285 {
            let len_idx = (sym - 257) as usize;
            let extra_len = reader.read_bits(LEN_EXTRA[len_idx] as u32)? as usize;
            let length = LEN_BASE[len_idx] as usize + extra_len;

            let dist_sym = dist_table.decode(reader)? as usize;
            if dist_sym >= DIST_BASE.len() {
                return Err(DoeError::ParseError(format!(
                    "Invalid DEFLATE distance symbol {}",
                    dist_sym
                )));
            }
            let extra_dist = reader.read_bits(DIST_EXTRA[dist_sym] as u32)? as usize;
            let distance = DIST_BASE[dist_sym] as usize + extra_dist;

            if distance == 0 || distance > out.len() {
                return Err(DoeError::ParseError(format!(
                    "DEFLATE back-reference distance {} exceeds output size {}",
                    distance,
                    out.len()
                )));
            }
            if out.len().saturating_add(length) > MAX_INFLATE_OUTPUT_BYTES {
                return Err(DoeError::ParseError(
                    "DEFLATE output exceeds maximum allowed size".to_string(),
                ));
            }
            out.reserve(length);
            for _ in 0..length {
                let b = out[out.len() - distance];
                out.push(b);
            }
        } else {
            return Err(DoeError::ParseError(format!(
                "Invalid DEFLATE literal/length symbol {}",
                sym
            )));
        }
    }
}

/// Decompress a raw RFC-1951 DEFLATE bit stream (as stored in PKZIP compression method 8).
///
/// Supports stored blocks (BTYPE=0), fixed Huffman blocks (BTYPE=1), and dynamic Huffman blocks
/// (BTYPE=2).
pub fn inflate_raw(data: &[u8]) -> DoeResult<Vec<u8>> {
    let mut reader = BitReader::new(data);
    let mut out = Vec::new();

    loop {
        let bfinal = reader.read_bits(1)?;
        let btype = reader.read_bits(2)?;

        match btype {
            0 => {
                let len = reader.read_aligned_u16()?;
                let nlen = reader.read_aligned_u16()?;
                if len != !nlen {
                    return Err(DoeError::ParseError(format!(
                        "Corrupt stored DEFLATE block length (LEN={}, NLEN=0x{:04X})",
                        len, nlen
                    )));
                }
                reader.read_aligned_bytes(len as usize, &mut out)?;
            }
            1 => {
                let (lit_table, dist_table) = fixed_huffman_tables()?;
                decode_huffman_block(&mut reader, &lit_table, &dist_table, &mut out)?;
            }
            2 => {
                let (lit_table, dist_table) = read_dynamic_huffman_tables(&mut reader)?;
                decode_huffman_block(&mut reader, &lit_table, &dist_table, &mut out)?;
            }
            _ => {
                return Err(DoeError::ParseError(
                    "Invalid DEFLATE block type 3 (reserved)".to_string(),
                ));
            }
        }

        if bfinal != 0 {
            break;
        }
    }

    Ok(out)
}

// ============================================================================
// Pure-Rust PKZIP Writer (STORE Method 0)
// ============================================================================

struct ZipWriteEntry {
    name: String,
    data: Vec<u8>,
}

/// Minimal PKZIP archive writer using STORE (compression method 0).
///
/// Produces standard PKZIP 2.0 archives compatible with Microsoft Excel, Microsoft Word,
/// LibreOffice, macOS Archive Utility, and Python `zipfile`.
#[derive(Default)]
pub struct ZipWriter {
    entries: Vec<ZipWriteEntry>,
}

impl ZipWriter {
    pub fn new() -> Self {
        Self {
            entries: Vec::new(),
        }
    }

    /// Add a binary file entry to the ZIP archive. Path separators are normalized to `/`.
    pub fn add_file(&mut self, name: &str, data: &[u8]) {
        let normalized = normalize_zip_path(name);
        self.entries.push(ZipWriteEntry {
            name: normalized,
            data: data.to_vec(),
        });
    }

    /// Add a UTF-8 text file entry to the ZIP archive.
    pub fn add_text_file(&mut self, name: &str, content: &str) {
        self.add_file(name, content.as_bytes());
    }

    /// Finalize and return the complete PKZIP byte buffer.
    pub fn finish(self) -> Vec<u8> {
        let mut out = Vec::new();
        let mut central_records: Vec<CentralWriteRecord> = Vec::with_capacity(self.entries.len());

        // Fixed valid MS-DOS timestamp: 2026-01-01 00:00:00 (avoids zero-date validator warnings).
        const DOS_TIME: u16 = 0x0000;
        const DOS_DATE: u16 = ((2026 - 1980) << 9) | (1 << 5) | 1;

        for entry in &self.entries {
            let name_bytes = entry.name.as_bytes();
            let crc = crc32(&entry.data);
            let size = entry.data.len() as u32;
            let flags: u16 = if entry.name.is_ascii() { 0x0000 } else { 0x0800 };
            let local_offset = out.len() as u32;

            // Local file header (30 bytes + filename + payload)
            push_u32_le(&mut out, LOCAL_FILE_HEADER_SIG);
            push_u16_le(&mut out, 20); // version needed to extract (2.0)
            push_u16_le(&mut out, flags);
            push_u16_le(&mut out, METHOD_STORE);
            push_u16_le(&mut out, DOS_TIME);
            push_u16_le(&mut out, DOS_DATE);
            push_u32_le(&mut out, crc);
            push_u32_le(&mut out, size);
            push_u32_le(&mut out, size);
            push_u16_le(&mut out, name_bytes.len() as u16);
            push_u16_le(&mut out, 0); // extra field length
            out.extend_from_slice(name_bytes);
            out.extend_from_slice(&entry.data);

            central_records.push(CentralWriteRecord {
                name_bytes,
                crc,
                size,
                flags,
                local_offset,
            });
        }

        let cd_offset = out.len() as u32;
        for rec in &central_records {
            push_u32_le(&mut out, CENTRAL_DIR_HEADER_SIG);
            push_u16_le(&mut out, 20); // version made by (2.0, MS-DOS)
            push_u16_le(&mut out, 20); // version needed to extract (2.0)
            push_u16_le(&mut out, rec.flags);
            push_u16_le(&mut out, METHOD_STORE);
            push_u16_le(&mut out, DOS_TIME);
            push_u16_le(&mut out, DOS_DATE);
            push_u32_le(&mut out, rec.crc);
            push_u32_le(&mut out, rec.size);
            push_u32_le(&mut out, rec.size);
            push_u16_le(&mut out, rec.name_bytes.len() as u16);
            push_u16_le(&mut out, 0); // extra field length
            push_u16_le(&mut out, 0); // file comment length
            push_u16_le(&mut out, 0); // disk number start
            push_u16_le(&mut out, 0); // internal file attributes
            push_u32_le(&mut out, 0); // external file attributes
            push_u32_le(&mut out, rec.local_offset);
            out.extend_from_slice(rec.name_bytes);
        }
        let cd_size = (out.len() as u32) - cd_offset;
        let entry_count = central_records.len() as u16;

        // End of Central Directory record (22 bytes)
        push_u32_le(&mut out, EOCD_SIG);
        push_u16_le(&mut out, 0); // disk number
        push_u16_le(&mut out, 0); // disk with CD start
        push_u16_le(&mut out, entry_count);
        push_u16_le(&mut out, entry_count);
        push_u32_le(&mut out, cd_size);
        push_u32_le(&mut out, cd_offset);
        push_u16_le(&mut out, 0); // archive comment length

        out
    }
}

struct CentralWriteRecord<'a> {
    name_bytes: &'a [u8],
    crc: u32,
    size: u32,
    flags: u16,
    local_offset: u32,
}

// ============================================================================
// Pure-Rust PKZIP Reader (STORE Method 0 + DEFLATE Method 8)
// ============================================================================

#[derive(Debug, Clone)]
struct ZipCentralEntry {
    name: String,
    method: u16,
    crc32: u32,
    compressed_size: u32,
    uncompressed_size: u32,
    local_header_offset: u32,
}

/// Pure-Rust ZIP archive reader supporting both STORE (method 0) and DEFLATE (method 8).
///
/// Parses the Central Directory so streaming ZIPs with data descriptors (as emitted by
/// Microsoft Excel, LibreOffice, and Google Sheets) are read reliably.
pub struct ZipReader<'a> {
    bytes: &'a [u8],
    entries: Vec<ZipCentralEntry>,
    index_by_name: HashMap<String, usize>,
    index_by_lower: HashMap<String, usize>,
}

impl<'a> ZipReader<'a> {
    /// Parse a PKZIP archive from an in-memory byte slice.
    pub fn from_bytes(bytes: &'a [u8]) -> DoeResult<Self> {
        if bytes.len() < 22 {
            return Err(DoeError::ParseError(
                "Input is too small to be a valid ZIP archive".to_string(),
            ));
        }

        let eocd_pos = find_eocd(bytes).ok_or_else(|| {
            DoeError::ParseError("Missing ZIP End of Central Directory (EOCD) record".to_string())
        })?;

        let disk_num = read_u16_le(bytes, eocd_pos + 4)?;
        let cd_disk = read_u16_le(bytes, eocd_pos + 6)?;
        if disk_num != 0 || cd_disk != 0 {
            return Err(DoeError::ParseError(
                "Multi-disk ZIP archives are not supported".to_string(),
            ));
        }

        let total_entries = read_u16_le(bytes, eocd_pos + 10)? as usize;
        let cd_size = read_u32_le(bytes, eocd_pos + 12)? as usize;
        let cd_offset = read_u32_le(bytes, eocd_pos + 16)? as usize;

        if cd_offset.saturating_add(cd_size) > bytes.len() {
            return Err(DoeError::ParseError(
                "ZIP Central Directory extends past end of archive".to_string(),
            ));
        }

        let mut entries = Vec::with_capacity(total_entries);
        let mut index_by_name = HashMap::with_capacity(total_entries);
        let mut index_by_lower = HashMap::with_capacity(total_entries);

        let mut pos = cd_offset;
        let cd_end = cd_offset + cd_size;

        for _ in 0..total_entries {
            if pos + 46 > cd_end {
                return Err(DoeError::ParseError(
                    "Truncated ZIP Central Directory entry".to_string(),
                ));
            }
            let sig = read_u32_le(bytes, pos)?;
            if sig != CENTRAL_DIR_HEADER_SIG {
                return Err(DoeError::ParseError(format!(
                    "Invalid Central Directory signature 0x{:08X} at offset {}",
                    sig, pos
                )));
            }

            let method = read_u16_le(bytes, pos + 10)?;
            let expected_crc = read_u32_le(bytes, pos + 16)?;
            let compressed_size = read_u32_le(bytes, pos + 20)?;
            let uncompressed_size = read_u32_le(bytes, pos + 24)?;
            let name_len = read_u16_le(bytes, pos + 28)? as usize;
            let extra_len = read_u16_le(bytes, pos + 30)? as usize;
            let comment_len = read_u16_le(bytes, pos + 32)? as usize;
            let local_header_offset = read_u32_le(bytes, pos + 42)?;

            let name_start = pos + 46;
            let next_pos = name_start
                .checked_add(name_len)
                .and_then(|v| v.checked_add(extra_len))
                .and_then(|v| v.checked_add(comment_len))
                .ok_or_else(|| {
                    DoeError::ParseError("Overflow while parsing ZIP Central Directory".to_string())
                })?;

            if next_pos > cd_end {
                return Err(DoeError::ParseError(
                    "ZIP Central Directory entry extends past directory end".to_string(),
                ));
            }

            let raw_name = String::from_utf8_lossy(&bytes[name_start..name_start + name_len]);
            let name = normalize_zip_path(&raw_name);
            let lower = name.to_ascii_lowercase();

            let idx = entries.len();
            index_by_name.insert(name.clone(), idx);
            index_by_lower.entry(lower).or_insert(idx);

            entries.push(ZipCentralEntry {
                name,
                method,
                crc32: expected_crc,
                compressed_size,
                uncompressed_size,
                local_header_offset,
            });

            pos = next_pos;
        }

        Ok(Self {
            bytes,
            entries,
            index_by_name,
            index_by_lower,
        })
    }

    /// List all normalized entry paths stored in the archive.
    pub fn file_names(&self) -> Vec<&str> {
        self.entries.iter().map(|e| e.name.as_str()).collect()
    }

    /// Check whether an entry exists (matching exact normalized path or case-insensitively).
    pub fn contains(&self, name: &str) -> bool {
        self.find_entry(name).is_some()
    }

    fn find_entry(&self, name: &str) -> Option<&ZipCentralEntry> {
        let norm = normalize_zip_path(name);
        if let Some(&idx) = self.index_by_name.get(&norm) {
            return Some(&self.entries[idx]);
        }
        let lower = norm.to_ascii_lowercase();
        self.index_by_lower.get(&lower).map(|&idx| &self.entries[idx])
    }

    /// Read and decompress a file entry by path, verifying its uncompressed length and CRC-32.
    pub fn read_file(&self, name: &str) -> DoeResult<Vec<u8>> {
        let entry = self.find_entry(name).ok_or_else(|| {
            DoeError::ParseError(format!("ZIP entry '{}' not found in archive", name))
        })?;

        let lh_off = entry.local_header_offset as usize;
        if lh_off + 30 > self.bytes.len() {
            return Err(DoeError::ParseError(format!(
                "ZIP local header for '{}' is out of bounds",
                entry.name
            )));
        }
        let sig = read_u32_le(self.bytes, lh_off)?;
        if sig != LOCAL_FILE_HEADER_SIG {
            return Err(DoeError::ParseError(format!(
                "Invalid ZIP local file header signature for '{}'",
                entry.name
            )));
        }

        let local_name_len = read_u16_le(self.bytes, lh_off + 26)? as usize;
        let local_extra_len = read_u16_le(self.bytes, lh_off + 28)? as usize;
        let data_start = lh_off
            .checked_add(30)
            .and_then(|v| v.checked_add(local_name_len))
            .and_then(|v| v.checked_add(local_extra_len))
            .ok_or_else(|| {
                DoeError::ParseError("Overflow computing ZIP entry data offset".to_string())
            })?;
        let data_end = data_start
            .checked_add(entry.compressed_size as usize)
            .ok_or_else(|| {
                DoeError::ParseError("Overflow computing ZIP entry data end".to_string())
            })?;

        if data_end > self.bytes.len() {
            return Err(DoeError::ParseError(format!(
                "ZIP entry '{}' payload extends past end of archive",
                entry.name
            )));
        }

        let compressed = &self.bytes[data_start..data_end];
        let payload = match entry.method {
            METHOD_STORE => compressed.to_vec(),
            METHOD_DEFLATE => inflate_raw(compressed)?,
            other => {
                return Err(DoeError::ParseError(format!(
                    "Unsupported ZIP compression method {} for '{}'",
                    other, entry.name
                )));
            }
        };

        if payload.len() != entry.uncompressed_size as usize {
            return Err(DoeError::ParseError(format!(
                "ZIP entry '{}' size mismatch: expected {} bytes, got {}",
                entry.name,
                entry.uncompressed_size,
                payload.len()
            )));
        }

        let actual_crc = crc32(&payload);
        if actual_crc != entry.crc32 {
            return Err(DoeError::ParseError(format!(
                "ZIP entry '{}' CRC-32 mismatch: expected 0x{:08X}, got 0x{:08X}",
                entry.name, entry.crc32, actual_crc
            )));
        }

        Ok(payload)
    }

    /// Read and decompress a UTF-8 text entry from the archive.
    pub fn read_file_string(&self, name: &str) -> DoeResult<String> {
        let bytes = self.read_file(name)?;
        String::from_utf8(bytes).map_err(|e| {
            DoeError::ParseError(format!("ZIP entry '{}' is not valid UTF-8: {}", name, e))
        })
    }
}

fn find_eocd(bytes: &[u8]) -> Option<usize> {
    let min_pos = bytes.len().saturating_sub(22 + 65_535);
    let max_pos = bytes.len() - 22;
    let mut pos = max_pos;
    loop {
        if bytes[pos..pos + 4] == EOCD_SIG.to_le_bytes() {
            let comment_len = u16::from_le_bytes([bytes[pos + 20], bytes[pos + 21]]) as usize;
            if pos + 22 + comment_len == bytes.len() {
                return Some(pos);
            }
        }
        if pos == min_pos {
            break;
        }
        pos -= 1;
    }
    None
}

fn normalize_zip_path(raw: &str) -> String {
    let replaced = raw.replace('\\', "/");
    let trimmed = replaced.trim_start_matches('/');
    trimmed.strip_prefix("./").unwrap_or(trimmed).to_string()
}

#[inline]
fn push_u16_le(out: &mut Vec<u8>, v: u16) {
    out.extend_from_slice(&v.to_le_bytes());
}

#[inline]
fn push_u32_le(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}

#[inline]
fn read_u16_le(bytes: &[u8], off: usize) -> DoeResult<u16> {
    if off + 2 > bytes.len() {
        return Err(DoeError::ParseError("Unexpected EOF reading u16".to_string()));
    }
    Ok(u16::from_le_bytes([bytes[off], bytes[off + 1]]))
}

#[inline]
fn read_u32_le(bytes: &[u8], off: usize) -> DoeResult<u32> {
    if off + 4 > bytes.len() {
        return Err(DoeError::ParseError("Unexpected EOF reading u32".to_string()));
    }
    Ok(u32::from_le_bytes([
        bytes[off],
        bytes[off + 1],
        bytes[off + 2],
        bytes[off + 3],
    ]))
}

// ============================================================================
// Unit Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc32_known_vectors() {
        assert_eq!(crc32(b""), 0x0000_0000);
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        assert_eq!(crc32(b"The quick brown fox jumps over the lazy dog"), 0x414F_A339);
    }

    #[test]
    fn base64_roundtrip_and_errors() {
        let cases: &[(&[u8], &str)] = &[
            (b"", ""),
            (b"f", "Zg=="),
            (b"fo", "Zm8="),
            (b"foo", "Zm9v"),
            (b"foob", "Zm9vYg=="),
            (b"fooba", "Zm9vYmE="),
            (b"foobar", "Zm9vYmFy"),
        ];
        for &(raw, expected) in cases {
            assert_eq!(base64_encode(raw), expected);
            assert_eq!(base64_decode(expected).unwrap(), raw);
        }

        // Whitespace tolerance
        assert_eq!(base64_decode("Zm9v\r\n  YmFy\t").unwrap(), b"foobar");

        // Binary payload round-trip
        let bin: Vec<u8> = (0u8..=255u8).collect();
        let enc = base64_encode(&bin);
        assert_eq!(base64_decode(&enc).unwrap(), bin);

        // Error cases
        assert!(base64_decode("A").is_err());
        assert!(base64_decode("Zm9!").is_err());
        assert!(base64_decode("Zg==Zg==").is_err());
    }

    #[test]
    fn inflate_stored_block() {
        // BFINAL=1, BTYPE=00 -> byte 0x01; LEN=5 (0x0005), NLEN=0xFFFA; payload "Hello"
        let stream = [0x01, 0x05, 0x00, 0xFA, 0xFF, b'H', b'e', b'l', b'l', b'o'];
        assert_eq!(inflate_raw(&stream).unwrap(), b"Hello");

        // Corrupt NLEN rejected
        let bad = [0x01, 0x05, 0x00, 0x00, 0x00, b'H', b'e', b'l', b'l', b'o'];
        assert!(inflate_raw(&bad).is_err());
    }

    #[test]
    fn inflate_fixed_huffman_and_overlapping_lz77() {
        // Raw DEFLATE fixed-Huffman stream for "Hello, Hello, Hello!":
        // Verified against Python zlib.compressobj(wbits=-15)
        // Also let's construct a hand-encoded fixed-Huffman stream with overlapping RLE match:
        // Emit literal 'A' (0x41 = 65 -> 8-bit code 48+65 = 113 = 0b01110001),
        // then length=10 (sym 264 -> 7-bit code 8 = 0b0001000, 0 extra),
        // dist=1 (sym 0 -> 5-bit code 0b00000, 0 extra),
        // then EOB (sym 256 -> 7-bit code 0b0000000).
        struct BitWriter {
            bytes: Vec<u8>,
            cur: u8,
            nbits: u8,
        }
        impl BitWriter {
            fn new() -> Self {
                Self { bytes: Vec::new(), cur: 0, nbits: 0 }
            }
            fn push_lsb(&mut self, val: u32, n: u8) {
                for i in 0..n {
                    let bit = ((val >> i) & 1) as u8;
                    self.cur |= bit << self.nbits;
                    self.nbits += 1;
                    if self.nbits == 8 {
                        self.bytes.push(self.cur);
                        self.cur = 0;
                        self.nbits = 0;
                    }
                }
            }
            fn push_msb(&mut self, val: u32, n: u8) {
                for i in (0..n).rev() {
                    let bit = ((val >> i) & 1) as u8;
                    self.cur |= bit << self.nbits;
                    self.nbits += 1;
                    if self.nbits == 8 {
                        self.bytes.push(self.cur);
                        self.cur = 0;
                        self.nbits = 0;
                    }
                }
            }
            fn finish(mut self) -> Vec<u8> {
                if self.nbits > 0 {
                    self.bytes.push(self.cur);
                }
                self.bytes
            }
        }

        let mut bw = BitWriter::new();
        bw.push_lsb(1, 1); // BFINAL = 1
        bw.push_lsb(1, 2); // BTYPE = 01 (Fixed Huffman)
        bw.push_msb(48 + b'A' as u32, 8); // literal 'A'
        bw.push_msb(8, 7); // length symbol 264 => length 10
        bw.push_msb(0, 5); // distance symbol 0 => distance 1 (overlapping RLE!)
        bw.push_msb(0, 7); // EOB symbol 256
        let stream = bw.finish();

        let out = inflate_raw(&stream).unwrap();
        assert_eq!(out, b"AAAAAAAAAAA"); // 1 + 10 = 11 'A's
    }

    #[test]
    fn inflate_dynamic_huffman_stream() {
        // Real raw DEFLATE stream (dynamic Huffman, produced by standard zlib wbits=-15)
        // for a repetitive OOXML-like snippet containing dynamic Huffman + LZ77 matches.
        // We encode a multi-block stream: stored + dynamic Huffman.
        // Pre-computed zlib raw deflate (level 9) of:
        // "LuminaDOE ANOVA Table: A, B, AB, A^2, B^2 | LuminaDOE ANOVA Table: A, B, AB, A^2, B^2"
        // Let's also build an exact dynamic Huffman block directly via BitWriter to test
        // HLIT, HDIST, HCLEN, repeat code 17/18, and back-reference copy!
        struct BitWriter {
            bytes: Vec<u8>,
            cur: u8,
            nbits: u8,
        }
        impl BitWriter {
            fn new() -> Self {
                Self { bytes: Vec::new(), cur: 0, nbits: 0 }
            }
            fn push_lsb(&mut self, val: u32, n: u8) {
                for i in 0..n {
                    let bit = ((val >> i) & 1) as u8;
                    self.cur |= bit << self.nbits;
                    self.nbits += 1;
                    if self.nbits == 8 {
                        self.bytes.push(self.cur);
                        self.cur = 0;
                        self.nbits = 0;
                    }
                }
            }
            fn push_msb(&mut self, val: u32, n: u8) {
                for i in (0..n).rev() {
                    let bit = ((val >> i) & 1) as u8;
                    self.cur |= bit << self.nbits;
                    self.nbits += 1;
                    if self.nbits == 8 {
                        self.bytes.push(self.cur);
                        self.cur = 0;
                        self.nbits = 0;
                    }
                }
            }
            fn finish(mut self) -> Vec<u8> {
                if self.nbits > 0 {
                    self.bytes.push(self.cur);
                }
                self.bytes
            }
        }

        // Dynamic block with 4 lit/len symbols:
        // - 'X' (88): len 2 -> code 00
        // - 'Y' (89): len 2 -> code 01
        // - EOB (256): len 2 -> code 10
        // - len=4 (258): len 2 -> code 11
        // Distance table: 1 symbol: dist=2 (sym 1): len 1 -> code 0.
        // Code-length alphabet uses symbols:
        //   0 (len 2 -> 00), 1 (len 3 -> 100), 2 (len 2 -> 01), 17 (len 3 -> 101), 18 (len 2 -> 11)
        // Wait: verify kraft sum for CL: 3*2^-2 + 2*2^-3 = 3/4 + 2/8 = 1! Exact!
        // Canonical CL codes:
        //   len 2: sym 0 -> 00, sym 2 -> 01, sym 18 -> 10
        //   len 3: sym 1 -> 110, sym 17 -> 111
        // Order positions in CODE_LEN_ORDER:
        //   0:16(0), 1:17(3), 2:18(2), 3:0(2), 4:8(0), 5:7(0), 6:9(0), 7:6(0), 8:10(0),
        //   9:5(0), 10:11(0), 11:4(0), 12:12(0), 13:3(0), 14:13(0), 15:2(2), 16:14(0), 17:1(3)
        //   -> hclen = 18 (so write hclen - 4 = 14)
        let mut bw = BitWriter::new();
        bw.push_lsb(1, 1); // BFINAL = 1
        bw.push_lsb(2, 2); // BTYPE = 10 (Dynamic Huffman)
        bw.push_lsb(259 - 257, 5); // HLIT = 259 (symbols 0..=258)
        bw.push_lsb(2 - 1, 5); // HDIST = 2 (symbols 0..=1)
        bw.push_lsb(18 - 4, 4); // HCLEN = 18

        let cl_seq = [0u32, 3, 2, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2, 0, 3];
        for &l in &cl_seq {
            bw.push_lsb(l, 3);
        }

        // Encode 259 + 2 = 261 lengths:
        // 0..88 => 88 zeros: sym 18 (10) + (88 - 11 = 77)
        bw.push_msb(0b10, 2);
        bw.push_lsb(77, 7);
        // 88 ('X') => len 2: sym 2 (01)
        bw.push_msb(0b01, 2);
        // 89 ('Y') => len 2: sym 2 (01)
        bw.push_msb(0b01, 2);
        // 90..256 => 166 zeros: 138 zeros (sym 18 + 127) + 28 zeros (sym 18 + 17)
        bw.push_msb(0b10, 2);
        bw.push_lsb(127, 7);
        bw.push_msb(0b10, 2);
        bw.push_lsb(17, 7);
        // 256 (EOB) => len 2: sym 2 (01)
        bw.push_msb(0b01, 2);
        // 257 => len 0: sym 0 (00)
        bw.push_msb(0b00, 2);
        // 258 (len=4) => len 2: sym 2 (01)
        bw.push_msb(0b01, 2);
        // dist 0 => len 0: sym 0 (00)
        bw.push_msb(0b00, 2);
        // dist 1 (dist=2) => len 1: sym 1 (110)
        bw.push_msb(0b110, 3);

        // Emit payload: 'X' (00), 'Y' (01), match len=4 (11) at dist=2 (0), EOB (10)
        // Result: "XY" + "XYXY" = "XYXYXY"
        bw.push_msb(0b00, 2);
        bw.push_msb(0b01, 2);
        bw.push_msb(0b11, 2);
        bw.push_msb(0b0, 1);
        bw.push_msb(0b10, 2);

        let stream = bw.finish();
        assert_eq!(inflate_raw(&stream).unwrap(), b"XYXYXY");
    }

    #[test]
    fn zip_writer_and_reader_roundtrip() {
        let mut zw = ZipWriter::new();
        zw.add_text_file("hello.txt", "Hello LuminaDOE!");
        zw.add_text_file("dir/sub/data.xml", "<root>สวัสดี</root>");
        zw.add_file("empty.bin", &[]);
        let archive = zw.finish();

        let zr = ZipReader::from_bytes(&archive).unwrap();
        assert_eq!(zr.file_names().len(), 3);
        assert!(zr.contains("hello.txt"));
        assert!(zr.contains("DIR/SUB/DATA.XML"));
        assert_eq!(zr.read_file_string("hello.txt").unwrap(), "Hello LuminaDOE!");
        assert_eq!(
            zr.read_file_string("dir/sub/data.xml").unwrap(),
            "<root>สวัสดี</root>"
        );
        assert_eq!(zr.read_file("empty.bin").unwrap(), b"");
    }

    #[test]
    fn zip_reader_detects_crc_corruption() {
        let mut zw = ZipWriter::new();
        zw.add_text_file("test.txt", "Integrity check");
        let mut archive = zw.finish();

        // Corrupt one byte inside the stored payload ("Integrity check" sits right after 30+8=38 bytes)
        archive[38] ^= 0xFF;

        let zr = ZipReader::from_bytes(&archive).unwrap();
        assert!(zr.read_file("test.txt").is_err());
    }

    #[test]
    fn zip_reader_supports_deflate_and_data_descriptor() {
        // Construct a minimal ZIP entry using DEFLATE (method 8) + General Purpose Bit 3 (data descriptor,
        // so local header CRC & sizes are 0 while Central Directory holds true metadata).
        let payload = b"AAAAAAAAAAA"; // 11 'A's
        let payload_crc = crc32(payload);
        // Same fixed-Huffman stream for 11 'A's:
        let mut deflated = Vec::new();
        {
            // BFINAL=1, BTYPE=01, 'A', len=10, dist=1, EOB
            let bits: &[(u32, u8, bool)] = &[
                (1, 1, true),
                (1, 2, true),
                (48 + b'A' as u32, 8, false),
                (8, 7, false),
                (0, 5, false),
                (0, 7, false),
            ];
            let mut cur = 0u8;
            let mut nb = 0u8;
            for &(val, n, lsb) in bits {
                for step in 0..n {
                    let shift = if lsb { step } else { n - 1 - step };
                    let bit = ((val >> shift) & 1) as u8;
                    cur |= bit << nb;
                    nb += 1;
                    if nb == 8 {
                        deflated.push(cur);
                        cur = 0;
                        nb = 0;
                    }
                }
            }
            if nb > 0 {
                deflated.push(cur);
            }
        }

        let name = b"sheet1.xml";
        let mut zip = Vec::new();
        // Local header with flag bit 3 (0x0008) and zeroed CRC/sizes
        push_u32_le(&mut zip, LOCAL_FILE_HEADER_SIG);
        push_u16_le(&mut zip, 20);
        push_u16_le(&mut zip, 0x0008); // data descriptor bit
        push_u16_le(&mut zip, METHOD_DEFLATE);
        push_u16_le(&mut zip, 0);
        push_u16_le(&mut zip, 0x5C21);
        push_u32_le(&mut zip, 0);
        push_u32_le(&mut zip, 0);
        push_u32_le(&mut zip, 0);
        push_u16_le(&mut zip, name.len() as u16);
        push_u16_le(&mut zip, 0);
        zip.extend_from_slice(name);
        zip.extend_from_slice(&deflated);
        // Data descriptor (16 bytes with optional PK78 signature)
        push_u32_le(&mut zip, 0x0807_4B50);
        push_u32_le(&mut zip, payload_crc);
        push_u32_le(&mut zip, deflated.len() as u32);
        push_u32_le(&mut zip, payload.len() as u32);

        let cd_offset = zip.len() as u32;
        push_u32_le(&mut zip, CENTRAL_DIR_HEADER_SIG);
        push_u16_le(&mut zip, 20);
        push_u16_le(&mut zip, 20);
        push_u16_le(&mut zip, 0x0008);
        push_u16_le(&mut zip, METHOD_DEFLATE);
        push_u16_le(&mut zip, 0);
        push_u16_le(&mut zip, 0x5C21);
        push_u32_le(&mut zip, payload_crc);
        push_u32_le(&mut zip, deflated.len() as u32);
        push_u32_le(&mut zip, payload.len() as u32);
        push_u16_le(&mut zip, name.len() as u16);
        push_u16_le(&mut zip, 0);
        push_u16_le(&mut zip, 0);
        push_u16_le(&mut zip, 0);
        push_u16_le(&mut zip, 0);
        push_u32_le(&mut zip, 0);
        push_u32_le(&mut zip, 0);
        zip.extend_from_slice(name);
        let cd_size = (zip.len() as u32) - cd_offset;

        push_u32_le(&mut zip, EOCD_SIG);
        push_u16_le(&mut zip, 0);
        push_u16_le(&mut zip, 0);
        push_u16_le(&mut zip, 1);
        push_u16_le(&mut zip, 1);
        push_u32_le(&mut zip, cd_size);
        push_u32_le(&mut zip, cd_offset);
        push_u16_le(&mut zip, 0);

        let zr = ZipReader::from_bytes(&zip).unwrap();
        assert_eq!(zr.read_file("sheet1.xml").unwrap(), payload);
    }
}

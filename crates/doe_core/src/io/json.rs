use std::sync::OnceLock;

use crate::error::{DoeError, DoeResult};
use crate::types::{
    AnalysisConfig, DesignKind, DesignTable, FactorDef, FactorType, FactorValue, ModelTerm,
    PointType, ResponseDef, RunRow, SumOfSquaresType, TransformSpec,
};

/// Current `.doex` project format version.
pub const DOEX_FORMAT_VERSION: &str = "1.0";

const MAX_JSON_DEPTH: usize = 256;

/// Zero-dependency JSON value representation (RFC 8259).
#[derive(Debug, Clone, PartialEq)]
pub enum JsonValue {
    Null,
    Bool(bool),
    Number(f64),
    String(String),
    Array(Vec<JsonValue>),
    Object(Vec<(String, JsonValue)>),
}

impl JsonValue {
    pub fn is_null(&self) -> bool {
        matches!(self, JsonValue::Null)
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            JsonValue::String(s) => Some(s.as_str()),
            _ => None,
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        match self {
            JsonValue::Number(n) if n.is_finite() => Some(*n),
            _ => None,
        }
    }

    pub fn as_u64(&self) -> Option<u64> {
        let n = self.as_f64()?;
        if n >= 0.0 && n.fract() == 0.0 && n <= (u64::MAX as f64) {
            Some(n as u64)
        } else {
            None
        }
    }

    pub fn as_usize(&self) -> Option<usize> {
        let u = self.as_u64()?;
        usize::try_from(u).ok()
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            JsonValue::Bool(b) => Some(*b),
            _ => None,
        }
    }

    pub fn as_array(&self) -> Option<&[JsonValue]> {
        match self {
            JsonValue::Array(arr) => Some(arr.as_slice()),
            _ => None,
        }
    }

    pub fn as_object(&self) -> Option<&[(String, JsonValue)]> {
        match self {
            JsonValue::Object(entries) => Some(entries.as_slice()),
            _ => None,
        }
    }

    /// Look up a field by key in a JSON object (last-key-wins if duplicates exist).
    pub fn get(&self, key: &str) -> Option<&JsonValue> {
        match self {
            JsonValue::Object(entries) => entries
                .iter()
                .rev()
                .find(|(k, _)| k == key)
                .map(|(_, v)| v),
            _ => None,
        }
    }

    /// Mutable lookup of a field by key in a JSON object.
    pub fn get_mut(&mut self, key: &str) -> Option<&mut JsonValue> {
        match self {
            JsonValue::Object(entries) => entries
                .iter_mut()
                .rev()
                .find(|(k, _)| k == key)
                .map(|(_, v)| v),
            _ => None,
        }
    }

    /// Serialize this value to compact RFC 8259 JSON.
    pub fn to_json_string(&self) -> String {
        to_json_string(self)
    }

    /// Serialize this value to indented (2-space) RFC 8259 JSON.
    pub fn to_json_pretty(&self) -> String {
        to_json_pretty(self)
    }
}

impl From<bool> for JsonValue {
    fn from(b: bool) -> Self {
        JsonValue::Bool(b)
    }
}

impl From<f64> for JsonValue {
    fn from(n: f64) -> Self {
        if n.is_finite() {
            JsonValue::Number(n)
        } else {
            JsonValue::Null
        }
    }
}

impl From<usize> for JsonValue {
    fn from(n: usize) -> Self {
        JsonValue::Number(n as f64)
    }
}

impl From<u64> for JsonValue {
    fn from(n: u64) -> Self {
        JsonValue::Number(n as f64)
    }
}

impl From<i64> for JsonValue {
    fn from(n: i64) -> Self {
        JsonValue::Number(n as f64)
    }
}

impl From<String> for JsonValue {
    fn from(s: String) -> Self {
        JsonValue::String(s)
    }
}

impl From<&str> for JsonValue {
    fn from(s: &str) -> Self {
        JsonValue::String(s.to_string())
    }
}

impl From<Vec<JsonValue>> for JsonValue {
    fn from(arr: Vec<JsonValue>) -> Self {
        JsonValue::Array(arr)
    }
}

// ---------------------------------------------------------------------------
// RFC-8259 Serializer
// ---------------------------------------------------------------------------

const JSON_NEEDS_ESCAPE: [u8; 256] = {
    let mut lut = [0u8; 256];
    let mut i = 0usize;
    while i < 0x20 {
        lut[i] = 1;
        i += 1;
    }
    lut[b'"' as usize] = 1;
    lut[b'\\' as usize] = 1;
    lut
};

const DEC_DIGITS_LUT: &[u8; 200] = b"\
    0001020304050607080910111213141516171819\
    2021222324252627282930313233343536373839\
    4041424344454647484950515253545556575859\
    6061626364656667686970717273747576777879\
    8081828384858687888990919293949596979899";

const INDENT_SPACES: &str = "                                                                ";

const MAX_EXACT_INT_F64: f64 = 9_007_199_254_740_991.0;

fn estimate_json_size(value: &JsonValue) -> usize {
    match value {
        JsonValue::Null => 4,
        JsonValue::Bool(b) => {
            if *b {
                4
            } else {
                5
            }
        }
        JsonValue::Number(_) => 18,
        JsonValue::String(s) => s.len() + 2,
        JsonValue::Array(items) => {
            if items.is_empty() {
                return 2;
            }
            let mut total = 1 + items.len();
            for item in items {
                total += estimate_json_size(item);
            }
            total
        }
        JsonValue::Object(entries) => {
            if entries.is_empty() {
                return 2;
            }
            let mut total = 1 + entries.len();
            for (k, v) in entries {
                total += k.len() + 3 + estimate_json_size(v);
            }
            total
        }
    }
}

fn estimate_json_pretty_size(value: &JsonValue, depth: usize) -> usize {
    match value {
        JsonValue::Null => 4,
        JsonValue::Bool(b) => {
            if *b {
                4
            } else {
                5
            }
        }
        JsonValue::Number(_) => 18,
        JsonValue::String(s) => s.len() + 2,
        JsonValue::Array(items) => {
            if items.is_empty() {
                return 2;
            }
            let child_indent = (depth + 1) * 2;
            let mut total = 4 + depth * 2 + items.len() * (child_indent + 2);
            for item in items {
                total += estimate_json_pretty_size(item, depth + 1);
            }
            total
        }
        JsonValue::Object(entries) => {
            if entries.is_empty() {
                return 2;
            }
            let child_indent = (depth + 1) * 2;
            let mut total = 4 + depth * 2 + entries.len() * (child_indent + 6);
            for (k, v) in entries {
                total += k.len() + estimate_json_pretty_size(v, depth + 1);
            }
            total
        }
    }
}

/// Serialize a `JsonValue` to compact RFC-8259 JSON.
/// Non-finite floats (`NaN`, `Infinity`, `-Infinity`) are serialized safely as `null`.
pub fn to_json_string(value: &JsonValue) -> String {
    let tables = dec_tables();
    let mut out = String::with_capacity(estimate_json_size(value));
    write_json_compact(value, tables, &mut out);
    out
}

/// Serialize a `JsonValue` to pretty-printed (2-space indented) RFC-8259 JSON.
/// Non-finite floats (`NaN`, `Infinity`, `-Infinity`) are serialized safely as `null`.
pub fn to_json_pretty(value: &JsonValue) -> String {
    let tables = dec_tables();
    let mut out = String::with_capacity(estimate_json_pretty_size(value, 0));
    write_json_pretty(value, tables, &mut out, 0);
    out
}

#[inline]
fn write_json_string_escaped(s: &str, out: &mut String) {
    out.push('"');
    let bytes = s.as_bytes();
    let mut chunk_start = 0usize;
    for (i, &b) in bytes.iter().enumerate() {
        if JSON_NEEDS_ESCAPE[b as usize] != 0 {
            if i > chunk_start {
                out.push_str(&s[chunk_start..i]);
            }
            match b {
                b'"' => out.push_str("\\\""),
                b'\\' => out.push_str("\\\\"),
                0x08 => out.push_str("\\b"),
                0x0C => out.push_str("\\f"),
                b'\n' => out.push_str("\\n"),
                b'\r' => out.push_str("\\r"),
                b'\t' => out.push_str("\\t"),
                c => {
                    const HEX: &[u8; 16] = b"0123456789abcdef";
                    let esc = [
                        b'\\',
                        b'u',
                        b'0',
                        b'0',
                        HEX[(c >> 4) as usize],
                        HEX[(c & 0x0F) as usize],
                    ];
                    if let Ok(esc_str) = std::str::from_utf8(&esc) {
                        out.push_str(esc_str);
                    }
                }
            }
            chunk_start = i + 1;
        }
    }
    if chunk_start < bytes.len() {
        out.push_str(&s[chunk_start..]);
    }
    out.push('"');
}

// ---------------------------------------------------------------------------
// Pure-Rust IEEE-754 Decimal Tables (Ryū d2s + Eisel-Lemire)
// ---------------------------------------------------------------------------

const EISEL_Q_MIN: i32 = -300;
const EISEL_Q_MAX: i32 = 300;

struct DecTables {
    /// Normalized 128-bit `5^i` for `i in 0..=325`: `(hi, lo, exp2)` with bit 127 set.
    pow5_pos: Vec<(u64, u64, i32)>,
    /// Normalized 128-bit `floor(2^(127+b) / 5^q)` for `q in 0..=300`: `(hi, lo, exp2)`.
    pow5_neg: Vec<(u64, u64, i32)>,
    /// Ryū 125-bit `floor(5^i / 2^(b-125))` for `i in 0..=325`: `(hi, lo)`.
    ryu_pow5: Vec<(u64, u64)>,
    /// Ryū 125-bit `floor(2^(124+b) / 5^q) + 1` for `q in 0..=291`: `(hi, lo)`.
    ryu_pow5_inv: Vec<(u64, u64)>,
}

static DEC_TABLES: OnceLock<DecTables> = OnceLock::new();

#[inline]
fn dec_tables() -> &'static DecTables {
    DEC_TABLES.get_or_init(DecTables::build)
}

impl DecTables {
    fn build() -> Self {
        fn big_mul5(limbs: &mut Vec<u64>) {
            let mut carry: u128 = 0;
            for x in limbs.iter_mut() {
                let p = (*x as u128) * 5 + carry;
                *x = p as u64;
                carry = p >> 64;
            }
            if carry > 0 {
                limbs.push(carry as u64);
            }
        }

        fn big_bit_len(limbs: &[u64]) -> usize {
            let mut top = limbs.len();
            while top > 1 && limbs[top - 1] == 0 {
                top -= 1;
            }
            (top - 1) * 64 + (64 - limbs[top - 1].leading_zeros() as usize)
        }

        fn big_shl1(limbs: &mut [u64]) {
            let mut carry = 0u64;
            for x in limbs.iter_mut() {
                let next_carry = *x >> 63;
                *x = (*x << 1) | carry;
                carry = next_carry;
            }
        }

        fn big_ge(a: &[u64], b: &[u64]) -> bool {
            let max_len = a.len().max(b.len());
            for idx in (0..max_len).rev() {
                let av = a.get(idx).copied().unwrap_or(0);
                let bv = b.get(idx).copied().unwrap_or(0);
                if av != bv {
                    return av > bv;
                }
            }
            true
        }

        fn big_sub(a: &mut [u64], b: &[u64]) {
            let mut borrow: u128 = 0;
            for (idx, av) in a.iter_mut().enumerate() {
                let bv = b.get(idx).copied().unwrap_or(0) as u128;
                let cur = *av as u128;
                let need = bv + borrow;
                if cur >= need {
                    *av = (cur - need) as u64;
                    borrow = 0;
                } else {
                    *av = ((1u128 << 64) + cur - need) as u64;
                    borrow = 1;
                }
            }
        }

        let mut pow5_pos = Vec::with_capacity(326);
        let mut pow5_neg = Vec::with_capacity(301);
        let mut ryu_pow5 = Vec::with_capacity(326);
        let mut ryu_pow5_inv = Vec::with_capacity(292);

        let mut limbs: Vec<u64> = Vec::with_capacity(14);
        limbs.push(1);
        let mut rem: Vec<u64> = Vec::with_capacity(15);

        for i in 0usize..=325 {
            let b = big_bit_len(&limbs);
            let (val128, exp2) = if b <= 64 {
                ((limbs[0] as u128) << (128 - b), (b as i32) - 128)
            } else if b <= 128 {
                let raw = ((limbs[1] as u128) << 64) | (limbs[0] as u128);
                (raw << (128 - b), (b as i32) - 128)
            } else {
                let shift = b - 128;
                let ws = shift / 64;
                let bs = shift % 64;
                let w0 = limbs[ws];
                let w1 = limbs[ws + 1];
                let w2 = limbs.get(ws + 2).copied().unwrap_or(0);
                let raw = if bs == 0 {
                    ((w1 as u128) << 64) | (w0 as u128)
                } else {
                    let lo = (w0 >> bs) | (w1 << (64 - bs));
                    let hi = (w1 >> bs) | (w2 << (64 - bs));
                    ((hi as u128) << 64) | (lo as u128)
                };
                (raw, shift as i32)
            };
            pow5_pos.push(((val128 >> 64) as u64, val128 as u64, exp2));
            let ryu_p = val128 >> 3;
            ryu_pow5.push(((ryu_p >> 64) as u64, ryu_p as u64));

            if i <= 300 {
                if i == 0 {
                    pow5_neg.push((1u64 << 63, 0u64, -127));
                    ryu_pow5_inv.push((1u64 << 61, 1u64));
                } else {
                    // Compute exact floor(2^(127 + b) / 5^i) via 127-step binary division.
                    // Since 2^(b-1) < 5^i < 2^b, quotient is strictly in (2^127, 2^128).
                    let need_limbs = (b / 64) + 2;
                    rem.clear();
                    rem.resize(need_limbs, 0);
                    rem[b / 64] = 1u64 << (b % 64);
                    big_sub(&mut rem, &limbs);
                    let mut quot: u128 = 1u128 << 127;
                    for bit in (0u32..127).rev() {
                        big_shl1(&mut rem);
                        if big_ge(&rem, &limbs) {
                            big_sub(&mut rem, &limbs);
                            quot |= 1u128 << bit;
                        }
                    }
                    pow5_neg.push(((quot >> 64) as u64, quot as u64, -(127 + b as i32)));
                    if i <= 291 {
                        let ryu_inv = (quot >> 3) + 1;
                        ryu_pow5_inv.push(((ryu_inv >> 64) as u64, ryu_inv as u64));
                    }
                }
            }

            if i < 325 {
                big_mul5(&mut limbs);
            }
        }

        Self {
            pow5_pos,
            pow5_neg,
            ryu_pow5,
            ryu_pow5_inv,
        }
    }
}

#[inline(always)]
fn pow5bits(e: i32) -> i32 {
    ((e * 1_217_359) >> 19) + 1
}

#[inline(always)]
fn log10_pow2(e: i32) -> i32 {
    (e * 78_913) >> 18
}

#[inline(always)]
fn log10_pow5(e: i32) -> i32 {
    (e * 732_923) >> 20
}

#[inline(always)]
fn mul_shift_64(m: u64, mul: (u64, u64), j: u32) -> u64 {
    let b0 = (m as u128) * (mul.1 as u128);
    let b2 = (m as u128) * (mul.0 as u128);
    (((b0 >> 64) + b2) >> (j - 64)) as u64
}

#[inline]
fn multiple_of_power_of_5(mut value: u64, p: u32) -> bool {
    let mut count = 0u32;
    while count < p {
        let q = value / 5;
        if value != q * 5 {
            return false;
        }
        value = q;
        count += 1;
    }
    true
}

#[inline]
fn write_u32_fixed4(v: u32, buf: &mut [u8], end: usize) {
    let hi = ((v / 100) as usize) * 2;
    let lo = ((v % 100) as usize) * 2;
    buf[end - 4] = DEC_DIGITS_LUT[hi];
    buf[end - 3] = DEC_DIGITS_LUT[hi + 1];
    buf[end - 2] = DEC_DIGITS_LUT[lo];
    buf[end - 1] = DEC_DIGITS_LUT[lo + 1];
}

#[inline]
fn write_u32_digits_into(mut v: u32, buf: &mut [u8], mut pos: usize) -> usize {
    while v >= 100 {
        let rem = ((v % 100) as usize) * 2;
        v /= 100;
        pos -= 2;
        buf[pos] = DEC_DIGITS_LUT[rem];
        buf[pos + 1] = DEC_DIGITS_LUT[rem + 1];
    }
    if v >= 10 {
        let rem = (v as usize) * 2;
        pos -= 2;
        buf[pos] = DEC_DIGITS_LUT[rem];
        buf[pos + 1] = DEC_DIGITS_LUT[rem + 1];
    } else {
        pos -= 1;
        buf[pos] = b'0' + (v as u8);
    }
    pos
}

#[inline]
fn write_u64_digits_into(mut v: u64, buf: &mut [u8; 24]) -> usize {
    let mut pos = buf.len();
    if v >= 100_000_000 {
        let lo = (v % 100_000_000) as u32;
        v /= 100_000_000;
        write_u32_fixed4(lo % 10_000, buf, pos);
        pos -= 4;
        write_u32_fixed4(lo / 10_000, buf, pos);
        pos -= 4;
        if v >= 100_000_000 {
            let mid = (v % 100_000_000) as u32;
            v /= 100_000_000;
            write_u32_fixed4(mid % 10_000, buf, pos);
            pos -= 4;
            write_u32_fixed4(mid / 10_000, buf, pos);
            pos -= 4;
        }
    }
    write_u32_digits_into(v as u32, buf, pos)
}

#[inline]
fn write_i64_fast(n: i64, out: &mut String) {
    let mut buf = [0u8; 24];
    let mut pos = write_u64_digits_into(n.unsigned_abs(), &mut buf);
    if n < 0 {
        pos -= 1;
        buf[pos] = b'-';
    }
    if let Ok(s) = std::str::from_utf8(&buf[pos..]) {
        out.push_str(s);
    }
}

/// Fast pure-Rust exact IEEE-754 shortest roundtrip `f64` formatter (fast integer path + Ryū `d2s`).
/// Expects a finite `f64`; writes `-0.0` cleanly as `"0"`.
#[inline]
pub(crate) fn write_f64_fast(n: f64, out: &mut String) {
    write_f64_fast_with_tables(n, dec_tables(), out);
}

#[inline]
fn write_f64_fast_with_tables(n: f64, tables: &DecTables, out: &mut String) {
    if n == 0.0 {
        out.push('0');
        return;
    }
    if (-MAX_EXACT_INT_F64..=MAX_EXACT_INT_F64).contains(&n) {
        let i = n as i64;
        if (i as f64) == n {
            write_i64_fast(i, out);
            return;
        }
    }
    write_f64_ryu(n, tables, out);
}

fn write_f64_ryu(n: f64, tables: &DecTables, out: &mut String) {
    let bits = n.to_bits();
    let neg = (bits >> 63) != 0;
    let ieee_m = bits & ((1u64 << 52) - 1);
    let ieee_e = ((bits >> 52) & 0x7FF) as i32;

    let (e2, m2) = if ieee_e == 0 {
        (1 - 1023 - 52 - 2, ieee_m)
    } else {
        (ieee_e - 1023 - 52 - 2, (1u64 << 52) | ieee_m)
    };
    let accept_bounds = (m2 & 1) == 0;
    let mv = 4 * m2;
    let mp = mv + 2;
    let mm_shift = u64::from(ieee_m != 0 || ieee_e <= 1);
    let mm = mv - 1 - mm_shift;

    let mut vr: u64;
    let mut vp: u64;
    let mut vm: u64;
    let e10: i32;
    let mut vr_tz = false;
    let mut vm_tz = false;

    if e2 >= 0 {
        let q = log10_pow2(e2) - i32::from(e2 > 3);
        e10 = q;
        let k = 125 + pow5bits(q) - 1;
        let shift = (-e2 + q + k) as u32;
        let mul = tables.ryu_pow5_inv[q as usize];
        vr = mul_shift_64(mv, mul, shift);
        vp = mul_shift_64(mp, mul, shift);
        vm = mul_shift_64(mm, mul, shift);
        if q <= 21 {
            if mv % 5 == 0 {
                vr_tz = multiple_of_power_of_5(mv, q as u32);
            } else if accept_bounds {
                vm_tz = multiple_of_power_of_5(mm, q as u32);
            } else if multiple_of_power_of_5(mp, q as u32) {
                vp -= 1;
            }
        }
    } else {
        let q = log10_pow5(-e2) - i32::from(-e2 > 1);
        e10 = q + e2;
        let i = -e2 - q;
        let k = pow5bits(i) - 125;
        let shift = (q - k) as u32;
        let mul = tables.ryu_pow5[i as usize];
        vr = mul_shift_64(mv, mul, shift);
        vp = mul_shift_64(mp, mul, shift);
        vm = mul_shift_64(mm, mul, shift);
        if q <= 1 {
            vr_tz = true;
            if accept_bounds {
                vm_tz = mm_shift == 1;
            } else {
                vp -= 1;
            }
        } else if q < 63 {
            vr_tz = mv.trailing_zeros() >= (q - 1) as u32;
        }
    }

    let mut removed: i32 = 0;
    let output: u64 = if vm_tz || vr_tz {
        let mut last_removed: u8 = 0;
        loop {
            let vp_div10 = vp / 10;
            let vm_div10 = vm / 10;
            if vp_div10 <= vm_div10 {
                break;
            }
            let vm_mod10 = vm - 10 * vm_div10;
            let vr_div10 = vr / 10;
            let vr_mod10 = (vr - 10 * vr_div10) as u8;
            vm_tz &= vm_mod10 == 0;
            vr_tz &= last_removed == 0;
            last_removed = vr_mod10;
            vr = vr_div10;
            vp = vp_div10;
            vm = vm_div10;
            removed += 1;
        }
        if vm_tz {
            loop {
                let vm_div10 = vm / 10;
                if vm != 10 * vm_div10 {
                    break;
                }
                let vp_div10 = vp / 10;
                let vr_div10 = vr / 10;
                let vr_mod10 = (vr - 10 * vr_div10) as u8;
                vr_tz &= last_removed == 0;
                last_removed = vr_mod10;
                vr = vr_div10;
                vp = vp_div10;
                vm = vm_div10;
                removed += 1;
            }
        }
        if vr_tz && last_removed == 5 && (vr & 1) == 0 {
            last_removed = 4;
        }
        let round_up = (vr == vm && (!accept_bounds || !vm_tz)) || last_removed >= 5;
        vr + u64::from(round_up)
    } else {
        let mut round_up = false;
        let vp_div100 = vp / 100;
        let vm_div100 = vm / 100;
        if vp_div100 > vm_div100 {
            let vr_div100 = vr / 100;
            let vr_mod100 = vr - 100 * vr_div100;
            round_up = vr_mod100 >= 50;
            vr = vr_div100;
            vp = vp_div100;
            vm = vm_div100;
            removed += 2;
        }
        loop {
            let vp_div10 = vp / 10;
            let vm_div10 = vm / 10;
            if vp_div10 <= vm_div10 {
                break;
            }
            let vr_div10 = vr / 10;
            let vr_mod10 = vr - 10 * vr_div10;
            round_up = vr_mod10 >= 5;
            vr = vr_div10;
            vp = vp_div10;
            vm = vm_div10;
            removed += 1;
        }
        vr + u64::from(vr == vm || round_up)
    };

    let exp10 = e10 + removed;

    // Format (output, exp10) into a single stack buffer and emit in one push_str.
    let mut dig_buf = [0u8; 24];
    let dstart = write_u64_digits_into(output, &mut dig_buf);
    let digits = &dig_buf[dstart..];
    let dlen = digits.len();
    let sci_exp = exp10 + (dlen as i32) - 1;

    let mut fmt_buf = [0u8; 32];
    let mut pos = 0usize;
    if neg {
        fmt_buf[pos] = b'-';
        pos += 1;
    }

    if (-4..16).contains(&sci_exp) {
        if exp10 >= 0 {
            fmt_buf[pos..pos + dlen].copy_from_slice(digits);
            pos += dlen;
            for _ in 0..exp10 {
                fmt_buf[pos] = b'0';
                pos += 1;
            }
        } else if sci_exp >= 0 {
            let int_len = (sci_exp + 1) as usize;
            fmt_buf[pos..pos + int_len].copy_from_slice(&digits[..int_len]);
            pos += int_len;
            fmt_buf[pos] = b'.';
            pos += 1;
            let frac_len = dlen - int_len;
            fmt_buf[pos..pos + frac_len].copy_from_slice(&digits[int_len..]);
            pos += frac_len;
        } else {
            fmt_buf[pos] = b'0';
            fmt_buf[pos + 1] = b'.';
            pos += 2;
            let lead_zeros = (-sci_exp - 1) as usize;
            for _ in 0..lead_zeros {
                fmt_buf[pos] = b'0';
                pos += 1;
            }
            fmt_buf[pos..pos + dlen].copy_from_slice(digits);
            pos += dlen;
        }
    } else {
        fmt_buf[pos] = digits[0];
        pos += 1;
        if dlen > 1 {
            fmt_buf[pos] = b'.';
            pos += 1;
            let rem = dlen - 1;
            fmt_buf[pos..pos + rem].copy_from_slice(&digits[1..]);
            pos += rem;
        }
        fmt_buf[pos] = b'e';
        pos += 1;
        let abs_e = if sci_exp < 0 {
            fmt_buf[pos] = b'-';
            pos += 1;
            (-sci_exp) as usize
        } else {
            sci_exp as usize
        };
        if abs_e >= 100 {
            let h = abs_e / 100;
            let r = (abs_e % 100) * 2;
            fmt_buf[pos] = b'0' + (h as u8);
            fmt_buf[pos + 1] = DEC_DIGITS_LUT[r];
            fmt_buf[pos + 2] = DEC_DIGITS_LUT[r + 1];
            pos += 3;
        } else if abs_e >= 10 {
            let r = abs_e * 2;
            fmt_buf[pos] = DEC_DIGITS_LUT[r];
            fmt_buf[pos + 1] = DEC_DIGITS_LUT[r + 1];
            pos += 2;
        } else {
            fmt_buf[pos] = b'0' + (abs_e as u8);
            pos += 1;
        }
    }

    if let Ok(s) = std::str::from_utf8(&fmt_buf[..pos]) {
        out.push_str(s);
    }
}

#[inline]
fn parse_f64_eisel_lemire(w: u64, q: i32, neg: bool, tables: &DecTables) -> Option<f64> {
    if w == 0 {
        return Some(if neg { -0.0 } else { 0.0 });
    }
    if !(EISEL_Q_MIN..=EISEL_Q_MAX).contains(&q) {
        return None;
    }
    let lz = w.leading_zeros();
    let wn = w << lz;
    let (hi, lo, exp5_2) = if q >= 0 {
        tables.pow5_pos[q as usize]
    } else {
        tables.pow5_neg[(-q) as usize]
    };

    let hi_prod = (wn as u128) * (hi as u128);
    let lo_prod = (wn as u128) * (lo as u128);
    let prod = hi_prod + (lo_prod >> 64);

    let upperbit = (prod >> 127) as u32;
    let sig_shift = 74 + upperbit;
    let sig_mask = (1u128 << sig_shift) - 1;
    let rem = prod & sig_mask;
    let half = 1u128 << (sig_shift - 1);
    if rem.abs_diff(half) <= 4 {
        return None;
    }

    let mut m = ((prod >> sig_shift) as u64) + u64::from(rem > half);
    let mut e2 = exp5_2 + 64 + q - (lz as i32) + (sig_shift as i32) + 52;
    if m == (1u64 << 53) {
        m >>= 1;
        e2 += 1;
    }
    let biased_exp = e2 + 1023;
    if biased_exp <= 0 || biased_exp >= 2047 {
        return None;
    }
    let sign_bit = (u64::from(neg)) << 63;
    let bits = sign_bit | ((biased_exp as u64) << 52) | (m & ((1u64 << 52) - 1));
    Some(f64::from_bits(bits))
}

#[inline]
fn write_json_number(n: f64, tables: &DecTables, out: &mut String) {
    if !n.is_finite() {
        out.push_str("null");
    } else {
        write_f64_fast_with_tables(n, tables, out);
    }
}

fn write_json_compact(value: &JsonValue, tables: &DecTables, out: &mut String) {
    match value {
        JsonValue::Null => out.push_str("null"),
        JsonValue::Bool(true) => out.push_str("true"),
        JsonValue::Bool(false) => out.push_str("false"),
        JsonValue::Number(n) => write_json_number(*n, tables, out),
        JsonValue::String(s) => write_json_string_escaped(s, out),
        JsonValue::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_json_compact(item, tables, out);
            }
            out.push(']');
        }
        JsonValue::Object(entries) => {
            out.push('{');
            for (i, (k, v)) in entries.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_json_string_escaped(k, out);
                out.push(':');
                write_json_compact(v, tables, out);
            }
            out.push('}');
        }
    }
}

#[inline]
fn write_indent(out: &mut String, depth: usize) {
    let mut rem = depth * 2;
    while rem >= INDENT_SPACES.len() {
        out.push_str(INDENT_SPACES);
        rem -= INDENT_SPACES.len();
    }
    if rem > 0 {
        out.push_str(&INDENT_SPACES[..rem]);
    }
}

fn write_json_pretty(value: &JsonValue, tables: &DecTables, out: &mut String, depth: usize) {
    match value {
        JsonValue::Null => out.push_str("null"),
        JsonValue::Bool(true) => out.push_str("true"),
        JsonValue::Bool(false) => out.push_str("false"),
        JsonValue::Number(n) => write_json_number(*n, tables, out),
        JsonValue::String(s) => write_json_string_escaped(s, out),
        JsonValue::Array(items) => {
            if items.is_empty() {
                out.push_str("[]");
                return;
            }
            out.push_str("[\n");
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push_str(",\n");
                }
                write_indent(out, depth + 1);
                write_json_pretty(item, tables, out, depth + 1);
            }
            out.push('\n');
            write_indent(out, depth);
            out.push(']');
        }
        JsonValue::Object(entries) => {
            if entries.is_empty() {
                out.push_str("{}");
                return;
            }
            out.push_str("{\n");
            for (i, (k, v)) in entries.iter().enumerate() {
                if i > 0 {
                    out.push_str(",\n");
                }
                write_indent(out, depth + 1);
                write_json_string_escaped(k, out);
                out.push_str(": ");
                write_json_pretty(v, tables, out, depth + 1);
            }
            out.push('\n');
            write_indent(out, depth);
            out.push('}');
        }
    }
}

// ---------------------------------------------------------------------------
// RFC-8259 Recursive-Descent Parser
// ---------------------------------------------------------------------------

/// Exact IEEE-754 powers of 10 (`10^0` through `10^22`). Every entry is exact in `f64`.
const EXACT_POW10: [f64; 23] = [
    1e0, 1e1, 1e2, 1e3, 1e4, 1e5, 1e6, 1e7, 1e8, 1e9, 1e10, 1e11, 1e12, 1e13, 1e14, 1e15, 1e16,
    1e17, 1e18, 1e19, 1e20, 1e21, 1e22,
];

/// Parse an RFC-8259 JSON document into a `JsonValue`.
pub fn parse_json(input: &str) -> DoeResult<JsonValue> {
    let trimmed = input.strip_prefix('\u{FEFF}').unwrap_or(input);
    let mut parser = JsonParser::new(trimmed);
    let value = parser.parse_value(0)?;
    parser.skip_ws();
    if parser.pos < parser.bytes.len() {
        return Err(parser.err("Unexpected trailing characters after JSON root value"));
    }
    Ok(value)
}

struct JsonParser<'a> {
    src: &'a str,
    bytes: &'a [u8],
    pos: usize,
    tables: &'static DecTables,
}

impl<'a> JsonParser<'a> {
    fn new(src: &'a str) -> Self {
        Self {
            src,
            bytes: src.as_bytes(),
            pos: 0,
            tables: dec_tables(),
        }
    }

    #[cold]
    fn err(&self, msg: impl Into<String>) -> DoeError {
        let (line, col) = self.line_col();
        DoeError::ParseError(format!(
            "JSON error at line {}, column {}: {}",
            line,
            col,
            msg.into()
        ))
    }

    fn line_col(&self) -> (usize, usize) {
        let mut line = 1usize;
        let mut col = 1usize;
        let mut limit = self.pos.min(self.src.len());
        while limit > 0 && !self.src.is_char_boundary(limit) {
            limit -= 1;
        }
        for ch in self.src[..limit].chars() {
            if ch == '\n' {
                line += 1;
                col = 1;
            } else {
                col += 1;
            }
        }
        (line, col)
    }

    #[inline(always)]
    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    #[inline]
    fn skip_ws(&mut self) {
        let bytes = self.bytes;
        let len = bytes.len();
        let mut pos = self.pos;
        while pos < len && matches!(bytes[pos], b' ' | b'\t' | b'\n' | b'\r') {
            pos += 1;
        }
        self.pos = pos;
    }

    fn parse_value(&mut self, depth: usize) -> DoeResult<JsonValue> {
        if depth > MAX_JSON_DEPTH {
            return Err(self.err("Maximum JSON nesting depth exceeded"));
        }
        self.skip_ws();
        let Some(b) = self.peek() else {
            return Err(self.err("Unexpected end of input"));
        };
        match b {
            b'n' => self.parse_null(),
            b't' => self.parse_true(),
            b'f' => self.parse_false(),
            b'"' => self.parse_string().map(JsonValue::String),
            b'[' => self.parse_array(depth + 1),
            b'{' => self.parse_object(depth + 1),
            b'-' | b'0'..=b'9' => self.parse_number(),
            _ => Err(self.err(format!("Unexpected character '{}'", b as char))),
        }
    }

    #[inline]
    fn expect_literal(&mut self, lit: &[u8]) -> DoeResult<()> {
        if self.bytes.get(self.pos..self.pos + lit.len()) == Some(lit) {
            self.pos += lit.len();
            Ok(())
        } else {
            let expected = std::str::from_utf8(lit).unwrap_or("?");
            Err(self.err(format!("Expected '{}'", expected)))
        }
    }

    fn parse_null(&mut self) -> DoeResult<JsonValue> {
        self.expect_literal(b"null")?;
        Ok(JsonValue::Null)
    }

    fn parse_true(&mut self) -> DoeResult<JsonValue> {
        self.expect_literal(b"true")?;
        Ok(JsonValue::Bool(true))
    }

    fn parse_false(&mut self) -> DoeResult<JsonValue> {
        self.expect_literal(b"false")?;
        Ok(JsonValue::Bool(false))
    }

    fn parse_number(&mut self) -> DoeResult<JsonValue> {
        let bytes = self.bytes;
        let len = bytes.len();
        let start = self.pos;
        let mut pos = start;

        let neg = if pos < len && bytes[pos] == b'-' {
            pos += 1;
            true
        } else {
            false
        };

        if pos >= len {
            self.pos = pos;
            return Err(self.err("Invalid JSON number"));
        }

        let mut mantissa: u64 = 0;
        let mut sig_digits: usize = 0;
        let mut frac_digits: usize = 0;
        let mut has_exp = false;
        let mut exp_val: i32 = 0;

        match bytes[pos] {
            b'0' => {
                pos += 1;
                if pos < len && bytes[pos].is_ascii_digit() {
                    self.pos = pos;
                    return Err(self.err("Leading zeros are not allowed in JSON numbers"));
                }
            }
            b @ b'1'..=b'9' => {
                mantissa = (b - b'0') as u64;
                sig_digits = 1;
                pos += 1;
                while pos < len {
                    let d = bytes[pos].wrapping_sub(b'0');
                    if d > 9 {
                        break;
                    }
                    if sig_digits < 19 {
                        mantissa = mantissa * 10 + (d as u64);
                    }
                    sig_digits += 1;
                    pos += 1;
                }
            }
            _ => {
                self.pos = pos;
                return Err(self.err("Invalid JSON number"));
            }
        }

        if pos < len && bytes[pos] == b'.' {
            pos += 1;
            if pos >= len || !bytes[pos].is_ascii_digit() {
                self.pos = pos;
                return Err(self.err("Expected digit after decimal point"));
            }
            if sig_digits == 0 {
                while pos < len && bytes[pos] == b'0' {
                    frac_digits += 1;
                    pos += 1;
                }
            }
            while pos < len {
                let d = bytes[pos].wrapping_sub(b'0');
                if d > 9 {
                    break;
                }
                frac_digits += 1;
                if sig_digits < 19 {
                    mantissa = mantissa * 10 + (d as u64);
                }
                sig_digits += 1;
                pos += 1;
            }
        }

        if pos < len && matches!(bytes[pos], b'e' | b'E') {
            has_exp = true;
            pos += 1;
            let exp_neg = if pos < len && matches!(bytes[pos], b'+' | b'-') {
                let is_neg = bytes[pos] == b'-';
                pos += 1;
                is_neg
            } else {
                false
            };
            if pos >= len || !bytes[pos].is_ascii_digit() {
                self.pos = pos;
                return Err(self.err("Expected digit in exponent"));
            }
            let mut abs_exp: i32 = 0;
            while pos < len {
                let d = bytes[pos].wrapping_sub(b'0');
                if d > 9 {
                    break;
                }
                if abs_exp < 10_000 {
                    abs_exp = abs_exp * 10 + (d as i32);
                }
                pos += 1;
            }
            exp_val = if exp_neg { -abs_exp } else { abs_exp };
        }

        self.pos = pos;

        // Fast path 1 (Clinger): <=15-digit mantissa (< 2^53) and exact power of 10 (<= 10^22).
        if !has_exp && sig_digits <= 15 && frac_digits < EXACT_POW10.len() {
            let mut val = mantissa as f64;
            if frac_digits > 0 {
                val /= EXACT_POW10[frac_digits];
            }
            if neg {
                val = -val;
            }
            return Ok(JsonValue::Number(val));
        }

        // Fast path 2 (Eisel-Lemire): <=19-digit mantissa with 128-bit power-of-5 scaling.
        if sig_digits <= 19 && frac_digits <= 1000 && exp_val.abs() <= 1000 {
            let q = exp_val - (frac_digits as i32);
            if let Some(val) = parse_f64_eisel_lemire(mantissa, q, neg, self.tables) {
                return Ok(JsonValue::Number(val));
            }
        }

        let slice = &self.src[start..pos];
        let val: f64 = slice
            .parse()
            .map_err(|_| self.err(format!("Invalid floating-point number '{}'", slice)))?;
        if !val.is_finite() {
            return Err(self.err(format!("JSON number out of finite f64 range: '{}'", slice)));
        }
        Ok(JsonValue::Number(val))
    }

    fn parse_hex4(&mut self) -> DoeResult<u16> {
        if self.pos + 4 > self.bytes.len() {
            return Err(self.err("Incomplete \\uXXXX escape sequence"));
        }
        let hex_bytes = &self.bytes[self.pos..self.pos + 4];
        let mut val: u16 = 0;
        for &b in hex_bytes {
            let nib = match b {
                b'0'..=b'9' => (b - b'0') as u16,
                b'a'..=b'f' => (b - b'a' + 10) as u16,
                b'A'..=b'F' => (b - b'A' + 10) as u16,
                _ => return Err(self.err("Invalid hex digits in \\uXXXX unicode escape")),
            };
            val = (val << 4) | nib;
        }
        self.pos += 4;
        Ok(val)
    }

    fn parse_string(&mut self) -> DoeResult<String> {
        if self.peek() != Some(b'"') {
            return Err(self.err("Expected '\"'"));
        }
        self.pos += 1;
        let start = self.pos;
        let bytes = self.bytes;
        let len = bytes.len();

        // Fast path: scan unescaped slice directly (UTF-8 multi-byte sequences have bytes >= 0x80,
        // so stopping only on '"', '\\', or < 0x20 always preserves UTF-8 char boundaries).
        let mut i = start;
        while i < len {
            let b = bytes[i];
            if b == b'"' {
                self.pos = i + 1;
                return Ok(self.src[start..i].to_string());
            }
            if b == b'\\' || b < 0x20 {
                break;
            }
            i += 1;
        }

        if i >= len {
            self.pos = len;
            return Err(self.err("Unterminated JSON string"));
        }
        if bytes[i] < 0x20 {
            self.pos = i;
            return Err(self.err("Unescaped control character in JSON string"));
        }

        // Slow path: string contains escape sequences; copy unescaped spans in bulk.
        let mut out = String::with_capacity((i - start) + 16);
        out.push_str(&self.src[start..i]);
        self.pos = i;

        while self.pos < len {
            let b = bytes[self.pos];
            match b {
                b'"' => {
                    self.pos += 1;
                    return Ok(out);
                }
                b'\\' => {
                    self.pos += 1;
                    let Some(esc) = self.peek() else {
                        return Err(self.err("Unterminated escape sequence in string"));
                    };
                    self.pos += 1;
                    match esc {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{0008}'),
                        b'f' => out.push('\u{000C}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let code = self.parse_hex4()?;
                            if (0xD800..=0xDBFF).contains(&code) {
                                // High surrogate: must be followed by \uXXXX low surrogate
                                if self.bytes.get(self.pos..self.pos + 2) != Some(b"\\u") {
                                    return Err(self.err("Unpaired high UTF-16 surrogate in string"));
                                }
                                self.pos += 2;
                                let low = self.parse_hex4()?;
                                if !(0xDC00..=0xDFFF).contains(&low) {
                                    return Err(self.err("Invalid low UTF-16 surrogate in string"));
                                }
                                let scalar = 0x10000
                                    + (((code as u32) - 0xD800) << 10)
                                    + ((low as u32) - 0xDC00);
                                let ch = char::from_u32(scalar)
                                    .ok_or_else(|| self.err("Invalid unicode scalar value"))?;
                                out.push(ch);
                            } else if (0xDC00..=0xDFFF).contains(&code) {
                                return Err(self.err("Unexpected lone low UTF-16 surrogate in string"));
                            } else {
                                let ch = char::from_u32(code as u32)
                                    .ok_or_else(|| self.err("Invalid unicode code point"))?;
                                out.push(ch);
                            }
                        }
                        _ => {
                            return Err(self.err(format!("Invalid escape sequence '\\{}'", esc as char)));
                        }
                    }
                }
                0x00..=0x1F => {
                    return Err(self.err("Unescaped control character in JSON string"));
                }
                _ => {
                    let chunk_start = self.pos;
                    let mut j = chunk_start + 1;
                    while j < len {
                        let bj = bytes[j];
                        if bj == b'"' || bj == b'\\' || bj < 0x20 {
                            break;
                        }
                        j += 1;
                    }
                    out.push_str(&self.src[chunk_start..j]);
                    self.pos = j;
                }
            }
        }

        Err(self.err("Unterminated JSON string"))
    }

    fn parse_array(&mut self, depth: usize) -> DoeResult<JsonValue> {
        self.pos += 1; // consume '['
        self.skip_ws();

        if self.peek() == Some(b']') {
            self.pos += 1;
            return Ok(JsonValue::Array(Vec::new()));
        }

        let mut items = Vec::with_capacity(4);
        loop {
            let val = self.parse_value(depth)?;
            items.push(val);
            self.skip_ws();
            match self.peek() {
                Some(b',') => {
                    self.pos += 1;
                }
                Some(b']') => {
                    self.pos += 1;
                    return Ok(JsonValue::Array(items));
                }
                _ => return Err(self.err("Expected ',' or ']' in JSON array")),
            }
        }
    }

    fn parse_object(&mut self, depth: usize) -> DoeResult<JsonValue> {
        self.pos += 1; // consume '{'
        self.skip_ws();

        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Ok(JsonValue::Object(Vec::new()));
        }

        let mut entries = Vec::with_capacity(8);
        loop {
            self.skip_ws();
            if self.peek() != Some(b'"') {
                return Err(self.err("Expected string key in JSON object"));
            }
            let key = self.parse_string()?;
            self.skip_ws();
            if self.peek() != Some(b':') {
                return Err(self.err("Expected ':' after object key"));
            }
            self.pos += 1;
            let val = self.parse_value(depth)?;
            entries.push((key, val));
            self.skip_ws();
            match self.peek() {
                Some(b',') => {
                    self.pos += 1;
                }
                Some(b'}') => {
                    self.pos += 1;
                    return Ok(JsonValue::Object(entries));
                }
                _ => return Err(self.err("Expected ',' or '}' in JSON object")),
            }
        }
    }
}

// ---------------------------------------------------------------------------
// .doex Project Serialization / Deserialization
// ---------------------------------------------------------------------------

/// Deserialized `.doex` project container holding format metadata, design table,
/// and optional saved analysis configurations.
#[derive(Debug, Clone, PartialEq)]
pub struct DoexProject {
    pub version: String,
    pub design: DesignTable,
    pub analyses: Vec<AnalysisConfig>,
}

impl DoexProject {
    pub fn new(design: DesignTable, analyses: Vec<AnalysisConfig>) -> Self {
        Self {
            version: DOEX_FORMAT_VERSION.to_string(),
            design,
            analyses,
        }
    }
}

fn require_field<'a>(obj: &'a JsonValue, key: &str, ctx: &str) -> DoeResult<&'a JsonValue> {
    obj.get(key)
        .ok_or_else(|| DoeError::ParseError(format!("Missing required field '{}' in {}", key, ctx)))
}

fn require_str<'a>(obj: &'a JsonValue, key: &str, ctx: &str) -> DoeResult<&'a str> {
    require_field(obj, key, ctx)?.as_str().ok_or_else(|| {
        DoeError::ParseError(format!("Field '{}' in {} must be a string", key, ctx))
    })
}

fn optional_str(obj: &JsonValue, key: &str, default: &str) -> DoeResult<String> {
    match obj.get(key) {
        None | Some(JsonValue::Null) => Ok(default.to_string()),
        Some(v) => v
            .as_str()
            .map(str::to_string)
            .ok_or_else(|| DoeError::ParseError(format!("Field '{}' must be a string", key))),
    }
}

fn require_f64(obj: &JsonValue, key: &str, ctx: &str) -> DoeResult<f64> {
    require_field(obj, key, ctx)?.as_f64().ok_or_else(|| {
        DoeError::ParseError(format!("Field '{}' in {} must be a finite number", key, ctx))
    })
}

fn optional_f64(obj: &JsonValue, key: &str, default: f64) -> DoeResult<f64> {
    match obj.get(key) {
        None | Some(JsonValue::Null) => Ok(default),
        Some(v) => v
            .as_f64()
            .ok_or_else(|| DoeError::ParseError(format!("Field '{}' must be a finite number", key))),
    }
}

fn require_usize(obj: &JsonValue, key: &str, ctx: &str) -> DoeResult<usize> {
    require_field(obj, key, ctx)?.as_usize().ok_or_else(|| {
        DoeError::ParseError(format!(
            "Field '{}' in {} must be a non-negative integer",
            key, ctx
        ))
    })
}

fn optional_bool(obj: &JsonValue, key: &str, default: bool) -> DoeResult<bool> {
    match obj.get(key) {
        None | Some(JsonValue::Null) => Ok(default),
        Some(v) => v
            .as_bool()
            .ok_or_else(|| DoeError::ParseError(format!("Field '{}' must be a boolean", key))),
    }
}

fn design_kind_from_str(s: &str) -> DoeResult<DesignKind> {
    match s {
        "TwoLevelFactorial" => Ok(DesignKind::TwoLevelFactorial),
        "FractionalFactorial" => Ok(DesignKind::FractionalFactorial),
        "PlackettBurman" => Ok(DesignKind::PlackettBurman),
        "GeneralFactorial" => Ok(DesignKind::GeneralFactorial),
        "CentralComposite" => Ok(DesignKind::CentralComposite),
        "BoxBehnken" => Ok(DesignKind::BoxBehnken),
        "DefinitiveScreening" => Ok(DesignKind::DefinitiveScreening),
        "DOptimal" => Ok(DesignKind::DOptimal),
        "HistoricalData" => Ok(DesignKind::HistoricalData),
        _ => Err(DoeError::ParseError(format!("Unknown DesignKind '{}'", s))),
    }
}

fn point_type_from_str(s: &str) -> DoeResult<PointType> {
    match s {
        "Factorial" => Ok(PointType::Factorial),
        "Axial" => Ok(PointType::Axial),
        "Center" => Ok(PointType::Center),
        "Vertex" => Ok(PointType::Vertex),
        "Edge" => Ok(PointType::Edge),
        "Custom" => Ok(PointType::Custom),
        _ => Err(DoeError::ParseError(format!("Unknown PointType '{}'", s))),
    }
}

fn ss_type_to_str(ss: SumOfSquaresType) -> &'static str {
    match ss {
        SumOfSquaresType::TypeI => "TypeI",
        SumOfSquaresType::TypeII => "TypeII",
        SumOfSquaresType::TypeIII => "TypeIII",
    }
}

fn ss_type_from_str(s: &str) -> DoeResult<SumOfSquaresType> {
    match s {
        "TypeI" => Ok(SumOfSquaresType::TypeI),
        "TypeII" => Ok(SumOfSquaresType::TypeII),
        "TypeIII" => Ok(SumOfSquaresType::TypeIII),
        _ => Err(DoeError::ParseError(format!("Unknown SumOfSquaresType '{}'", s))),
    }
}

fn factor_def_to_json(f: &FactorDef) -> JsonValue {
    let mut entries = vec![
        ("id".to_string(), JsonValue::from(f.id.as_str())),
        ("name".to_string(), JsonValue::from(f.name.as_str())),
        ("units".to_string(), JsonValue::from(f.units.as_str())),
    ];
    match &f.kind {
        FactorType::Numeric { low, high } => {
            entries.push(("type".to_string(), JsonValue::from("Numeric")));
            entries.push(("low".to_string(), JsonValue::from(*low)));
            entries.push(("high".to_string(), JsonValue::from(*high)));
        }
        FactorType::Categoric { levels } => {
            entries.push(("type".to_string(), JsonValue::from("Categoric")));
            entries.push((
                "levels".to_string(),
                JsonValue::Array(levels.iter().map(|l| JsonValue::from(l.as_str())).collect()),
            ));
        }
    }
    JsonValue::Object(entries)
}

fn factor_def_from_json(val: &JsonValue, idx: usize) -> DoeResult<FactorDef> {
    let ctx = format!("factors[{}]", idx);
    let id = require_str(val, "id", &ctx)?.to_string();
    let name = require_str(val, "name", &ctx)?.to_string();
    let units = optional_str(val, "units", "")?;
    let ftype = require_str(val, "type", &ctx)?;
    let kind = match ftype {
        "Numeric" => {
            let low = require_f64(val, "low", &ctx)?;
            let high = require_f64(val, "high", &ctx)?;
            FactorType::Numeric { low, high }
        }
        "Categoric" => {
            let arr = require_field(val, "levels", &ctx)?.as_array().ok_or_else(|| {
                DoeError::ParseError(format!("Field 'levels' in {} must be an array", ctx))
            })?;
            let mut levels = Vec::with_capacity(arr.len());
            for (li, lv) in arr.iter().enumerate() {
                let s = lv.as_str().ok_or_else(|| {
                    DoeError::ParseError(format!("{} levels[{}] must be a string", ctx, li))
                })?;
                levels.push(s.to_string());
            }
            if levels.is_empty() {
                return Err(DoeError::ParseError(format!(
                    "Categoric factor '{}' must have at least one level",
                    name
                )));
            }
            FactorType::Categoric { levels }
        }
        _ => {
            return Err(DoeError::ParseError(format!(
                "Unknown factor type '{}' in {}",
                ftype, ctx
            )));
        }
    };
    Ok(FactorDef {
        id,
        name,
        units,
        kind,
    })
}

fn response_def_to_json(r: &ResponseDef) -> JsonValue {
    JsonValue::Object(vec![
        ("id".to_string(), JsonValue::from(r.id.as_str())),
        ("name".to_string(), JsonValue::from(r.name.as_str())),
        ("units".to_string(), JsonValue::from(r.units.as_str())),
    ])
}

fn response_def_from_json(val: &JsonValue, idx: usize) -> DoeResult<ResponseDef> {
    let ctx = format!("responses[{}]", idx);
    let id = require_str(val, "id", &ctx)?.to_string();
    let name = require_str(val, "name", &ctx)?.to_string();
    let units = optional_str(val, "units", "")?;
    Ok(ResponseDef { id, name, units })
}

fn run_row_to_json(row: &RunRow) -> JsonValue {
    let factors = row
        .factors
        .iter()
        .map(|fv| match fv {
            FactorValue::Numeric(v) => JsonValue::from(*v),
            FactorValue::Categoric(s) => JsonValue::from(s.as_str()),
        })
        .collect();

    let responses = row
        .responses
        .iter()
        .map(|r| match r {
            Some(v) if v.is_finite() => JsonValue::Number(*v),
            _ => JsonValue::Null,
        })
        .collect();

    JsonValue::Object(vec![
        ("std_order".to_string(), JsonValue::from(row.std_order)),
        ("run_order".to_string(), JsonValue::from(row.run_order)),
        ("block".to_string(), JsonValue::from(row.block)),
        ("point_type".to_string(), JsonValue::from(row.point_type.as_str())),
        ("factors".to_string(), JsonValue::Array(factors)),
        ("responses".to_string(), JsonValue::Array(responses)),
        ("ignored".to_string(), JsonValue::Bool(row.ignored)),
        ("note".to_string(), JsonValue::from(row.note.as_str())),
    ])
}

fn run_row_from_json(
    val: &JsonValue,
    idx: usize,
    factor_defs: &[FactorDef],
    num_responses: usize,
) -> DoeResult<RunRow> {
    let entries = val.as_object().ok_or_else(|| {
        DoeError::ParseError(format!("Missing required field 'std_order' in rows[{}]", idx))
    })?;

    // Single pass (last-key-wins, identical to JsonValue::get)
    let mut f_std_order: Option<&JsonValue> = None;
    let mut f_run_order: Option<&JsonValue> = None;
    let mut f_block: Option<&JsonValue> = None;
    let mut f_point_type: Option<&JsonValue> = None;
    let mut f_factors: Option<&JsonValue> = None;
    let mut f_responses: Option<&JsonValue> = None;
    let mut f_ignored: Option<&JsonValue> = None;
    let mut f_note: Option<&JsonValue> = None;

    for (k, v) in entries {
        match k.as_str() {
            "std_order" => f_std_order = Some(v),
            "run_order" => f_run_order = Some(v),
            "block" => f_block = Some(v),
            "point_type" => f_point_type = Some(v),
            "factors" => f_factors = Some(v),
            "responses" => f_responses = Some(v),
            "ignored" => f_ignored = Some(v),
            "note" => f_note = Some(v),
            _ => {}
        }
    }

    let std_order = f_std_order
        .ok_or_else(|| {
            DoeError::ParseError(format!("Missing required field 'std_order' in rows[{}]", idx))
        })?
        .as_usize()
        .ok_or_else(|| {
            DoeError::ParseError(format!(
                "Field 'std_order' in rows[{}] must be a non-negative integer",
                idx
            ))
        })?;
    let run_order = f_run_order
        .ok_or_else(|| {
            DoeError::ParseError(format!("Missing required field 'run_order' in rows[{}]", idx))
        })?
        .as_usize()
        .ok_or_else(|| {
            DoeError::ParseError(format!(
                "Field 'run_order' in rows[{}] must be a non-negative integer",
                idx
            ))
        })?;
    let block = match f_block {
        None | Some(JsonValue::Null) => 1,
        Some(v) => v.as_usize().ok_or_else(|| {
            DoeError::ParseError(format!(
                "Field 'block' in rows[{}] must be a non-negative integer",
                idx
            ))
        })?,
    };
    let point_type = match f_point_type {
        None | Some(JsonValue::Null) => PointType::Custom,
        Some(v) => {
            let s = v.as_str().ok_or_else(|| {
                DoeError::ParseError(format!("Field 'point_type' in rows[{}] must be a string", idx))
            })?;
            point_type_from_str(s)?
        }
    };

    let raw_factors = f_factors
        .ok_or_else(|| {
            DoeError::ParseError(format!("Missing required field 'factors' in rows[{}]", idx))
        })?
        .as_array()
        .ok_or_else(|| {
            DoeError::ParseError(format!("Field 'factors' in rows[{}] must be an array", idx))
        })?;
    if raw_factors.len() != factor_defs.len() {
        return Err(DoeError::ParseError(format!(
            "rows[{}] has {} factor values, expected {}",
            idx,
            raw_factors.len(),
            factor_defs.len()
        )));
    }
    let mut factors = Vec::with_capacity(factor_defs.len());
    for (fi, (fv_json, fdef)) in raw_factors.iter().zip(factor_defs.iter()).enumerate() {
        let fv = match &fdef.kind {
            FactorType::Numeric { .. } => {
                let n = fv_json.as_f64().ok_or_else(|| {
                    DoeError::ParseError(format!(
                        "rows[{}].factors[{}] ('{}') must be a finite number",
                        idx, fi, fdef.name
                    ))
                })?;
                FactorValue::Numeric(n)
            }
            FactorType::Categoric { .. } => {
                let s = fv_json.as_str().ok_or_else(|| {
                    DoeError::ParseError(format!(
                        "rows[{}].factors[{}] ('{}') must be a string",
                        idx, fi, fdef.name
                    ))
                })?;
                FactorValue::Categoric(s.to_string())
            }
        };
        factors.push(fv);
    }

    let raw_responses = match f_responses {
        None | Some(JsonValue::Null) if num_responses == 0 => &[][..],
        Some(v) => v.as_array().ok_or_else(|| {
            DoeError::ParseError(format!("Field 'responses' in rows[{}] must be an array", idx))
        })?,
        None => {
            return Err(DoeError::ParseError(format!(
                "Missing required field 'responses' in rows[{}]",
                idx
            )));
        }
    };
    if raw_responses.len() != num_responses {
        return Err(DoeError::ParseError(format!(
            "rows[{}] has {} response values, expected {}",
            idx,
            raw_responses.len(),
            num_responses
        )));
    }
    let mut responses = Vec::with_capacity(num_responses);
    for (ri, rv_json) in raw_responses.iter().enumerate() {
        match rv_json {
            JsonValue::Null => responses.push(None),
            JsonValue::Number(v) if v.is_finite() => responses.push(Some(*v)),
            _ => {
                return Err(DoeError::ParseError(format!(
                    "rows[{}].responses[{}] must be a finite number or null",
                    idx, ri
                )));
            }
        }
    }

    let ignored = match f_ignored {
        None | Some(JsonValue::Null) => false,
        Some(v) => v
            .as_bool()
            .ok_or_else(|| DoeError::ParseError("Field 'ignored' must be a boolean".into()))?,
    };
    let note = match f_note {
        None | Some(JsonValue::Null) => String::new(),
        Some(v) => v
            .as_str()
            .map(str::to_string)
            .ok_or_else(|| DoeError::ParseError("Field 'note' must be a string".into()))?,
    };

    Ok(RunRow {
        std_order,
        run_order,
        block,
        point_type,
        factors,
        responses,
        ignored,
        note,
    })
}

/// Convert a `DesignTable` to a `JsonValue`.
pub fn design_table_to_json(table: &DesignTable) -> JsonValue {
    JsonValue::Object(vec![
        ("name".to_string(), JsonValue::from(table.name.as_str())),
        ("kind".to_string(), JsonValue::from(table.kind.as_str())),
        (
            "factors".to_string(),
            JsonValue::Array(table.factors.iter().map(factor_def_to_json).collect()),
        ),
        (
            "responses".to_string(),
            JsonValue::Array(table.responses.iter().map(response_def_to_json).collect()),
        ),
        (
            "rows".to_string(),
            JsonValue::Array(table.rows.iter().map(run_row_to_json).collect()),
        ),
        ("notes".to_string(), JsonValue::from(table.notes.as_str())),
    ])
}

/// Reconstruct a `DesignTable` from a `JsonValue`.
pub fn design_table_from_json(val: &JsonValue) -> DoeResult<DesignTable> {
    let ctx = "DesignTable";
    if val.as_object().is_none() {
        return Err(DoeError::ParseError("DesignTable must be a JSON object".into()));
    }
    let name = require_str(val, "name", ctx)?.to_string();
    let kind = design_kind_from_str(require_str(val, "kind", ctx)?)?;

    let raw_factors = require_field(val, "factors", ctx)?.as_array().ok_or_else(|| {
        DoeError::ParseError("Field 'factors' in DesignTable must be an array".into())
    })?;
    let mut factors = Vec::with_capacity(raw_factors.len());
    for (i, fv) in raw_factors.iter().enumerate() {
        factors.push(factor_def_from_json(fv, i)?);
    }

    let raw_responses = match val.get("responses") {
        None | Some(JsonValue::Null) => &[][..],
        Some(v) => v.as_array().ok_or_else(|| {
            DoeError::ParseError("Field 'responses' in DesignTable must be an array".into())
        })?,
    };
    let mut responses = Vec::with_capacity(raw_responses.len());
    for (i, rv) in raw_responses.iter().enumerate() {
        responses.push(response_def_from_json(rv, i)?);
    }

    let raw_rows = require_field(val, "rows", ctx)?.as_array().ok_or_else(|| {
        DoeError::ParseError("Field 'rows' in DesignTable must be an array".into())
    })?;
    let mut rows = Vec::with_capacity(raw_rows.len());
    for (i, row_val) in raw_rows.iter().enumerate() {
        rows.push(run_row_from_json(row_val, i, &factors, responses.len())?);
    }

    let notes = optional_str(val, "notes", "")?;

    Ok(DesignTable {
        name,
        kind,
        factors,
        responses,
        rows,
        notes,
    })
}

/// Serialize a `TransformSpec` into a `JsonValue`.
pub fn transform_spec_to_json(spec: &TransformSpec) -> JsonValue {
    match *spec {
        TransformSpec::None => {
            JsonValue::Object(vec![("type".to_string(), JsonValue::from("None"))])
        }
        TransformSpec::Sqrt { k } => JsonValue::Object(vec![
            ("type".to_string(), JsonValue::from("Sqrt")),
            ("k".to_string(), JsonValue::from(k)),
        ]),
        TransformSpec::NaturalLog { k } => JsonValue::Object(vec![
            ("type".to_string(), JsonValue::from("NaturalLog")),
            ("k".to_string(), JsonValue::from(k)),
        ]),
        TransformSpec::Log10 { k } => JsonValue::Object(vec![
            ("type".to_string(), JsonValue::from("Log10")),
            ("k".to_string(), JsonValue::from(k)),
        ]),
        TransformSpec::InverseSqrt { k } => JsonValue::Object(vec![
            ("type".to_string(), JsonValue::from("InverseSqrt")),
            ("k".to_string(), JsonValue::from(k)),
        ]),
        TransformSpec::Inverse { k } => JsonValue::Object(vec![
            ("type".to_string(), JsonValue::from("Inverse")),
            ("k".to_string(), JsonValue::from(k)),
        ]),
        TransformSpec::Power { lambda, k } => JsonValue::Object(vec![
            ("type".to_string(), JsonValue::from("Power")),
            ("lambda".to_string(), JsonValue::from(lambda)),
            ("k".to_string(), JsonValue::from(k)),
        ]),
        TransformSpec::Logit { lower, upper } => JsonValue::Object(vec![
            ("type".to_string(), JsonValue::from("Logit")),
            ("lower".to_string(), JsonValue::from(lower)),
            ("upper".to_string(), JsonValue::from(upper)),
        ]),
        TransformSpec::ArcSinSqrt { k } => JsonValue::Object(vec![
            ("type".to_string(), JsonValue::from("ArcSinSqrt")),
            ("k".to_string(), JsonValue::from(k)),
        ]),
    }
}

/// Deserialize a `TransformSpec` from a `JsonValue`.
pub fn transform_spec_from_json(val: &JsonValue) -> DoeResult<TransformSpec> {
    let ctx = "TransformSpec";
    if let Some(s) = val.as_str() {
        if s == "None" {
            return Ok(TransformSpec::None);
        }
        return Err(DoeError::ParseError(format!(
            "TransformSpec string '{}' is unsupported; use object form",
            s
        )));
    }
    if val.as_object().is_none() {
        return Err(DoeError::ParseError(
            "TransformSpec must be a JSON object".into(),
        ));
    }
    let kind = require_str(val, "type", ctx)?;
    match kind {
        "None" => Ok(TransformSpec::None),
        "Sqrt" => Ok(TransformSpec::Sqrt {
            k: optional_f64(val, "k", 0.0)?,
        }),
        "NaturalLog" => Ok(TransformSpec::NaturalLog {
            k: optional_f64(val, "k", 0.0)?,
        }),
        "Log10" => Ok(TransformSpec::Log10 {
            k: optional_f64(val, "k", 0.0)?,
        }),
        "InverseSqrt" => Ok(TransformSpec::InverseSqrt {
            k: optional_f64(val, "k", 0.0)?,
        }),
        "Inverse" => Ok(TransformSpec::Inverse {
            k: optional_f64(val, "k", 0.0)?,
        }),
        "Power" => Ok(TransformSpec::Power {
            lambda: require_f64(val, "lambda", ctx)?,
            k: optional_f64(val, "k", 0.0)?,
        }),
        "Logit" => Ok(TransformSpec::Logit {
            lower: require_f64(val, "lower", ctx)?,
            upper: require_f64(val, "upper", ctx)?,
        }),
        "ArcSinSqrt" => Ok(TransformSpec::ArcSinSqrt {
            k: optional_f64(val, "k", 0.0)?,
        }),
        _ => Err(DoeError::ParseError(format!(
            "Unknown TransformSpec type '{}'",
            kind
        ))),
    }
}

fn model_term_to_json(term: &ModelTerm) -> JsonValue {
    JsonValue::Array(
        term.powers
            .iter()
            .map(|&(idx, exp)| {
                JsonValue::Array(vec![JsonValue::from(idx), JsonValue::from(exp as usize)])
            })
            .collect(),
    )
}

fn model_term_from_json(val: &JsonValue, term_idx: usize) -> DoeResult<ModelTerm> {
    let arr = val.as_array().ok_or_else(|| {
        DoeError::ParseError(format!("terms[{}] must be an array of [factor_idx, exp] pairs", term_idx))
    })?;
    let mut powers = Vec::with_capacity(arr.len());
    for (pi, pair_val) in arr.iter().enumerate() {
        let pair = pair_val.as_array().ok_or_else(|| {
            DoeError::ParseError(format!("terms[{}][{}] must be a 2-element array", term_idx, pi))
        })?;
        if pair.len() != 2 {
            return Err(DoeError::ParseError(format!(
                "terms[{}][{}] must have exactly 2 elements [factor_idx, exponent]",
                term_idx, pi
            )));
        }
        let factor_idx = pair[0].as_usize().ok_or_else(|| {
            DoeError::ParseError(format!(
                "terms[{}][{}][0] must be a non-negative integer factor index",
                term_idx, pi
            ))
        })?;
        let exp_u64 = pair[1].as_u64().ok_or_else(|| {
            DoeError::ParseError(format!(
                "terms[{}][{}][1] must be a non-negative integer exponent",
                term_idx, pi
            ))
        })?;
        let exp = u8::try_from(exp_u64).map_err(|_| {
            DoeError::ParseError(format!(
                "terms[{}][{}][1] exponent {} exceeds u8 range",
                term_idx, pi, exp_u64
            ))
        })?;
        powers.push((factor_idx, exp));
    }
    Ok(ModelTerm::new(powers))
}

/// Convert an `AnalysisConfig` to a `JsonValue`.
pub fn analysis_config_to_json(config: &AnalysisConfig) -> JsonValue {
    JsonValue::Object(vec![
        (
            "response_index".to_string(),
            JsonValue::from(config.response_index),
        ),
        (
            "transform".to_string(),
            transform_spec_to_json(&config.transform),
        ),
        (
            "terms".to_string(),
            JsonValue::Array(config.terms.iter().map(model_term_to_json).collect()),
        ),
        (
            "include_blocks".to_string(),
            JsonValue::Bool(config.include_blocks),
        ),
        (
            "include_curvature".to_string(),
            JsonValue::Bool(config.include_curvature),
        ),
        (
            "ss_type".to_string(),
            JsonValue::from(ss_type_to_str(config.ss_type)),
        ),
        ("alpha".to_string(), JsonValue::from(config.alpha)),
    ])
}

/// Reconstruct an `AnalysisConfig` from a `JsonValue`.
pub fn analysis_config_from_json(val: &JsonValue) -> DoeResult<AnalysisConfig> {
    let ctx = "AnalysisConfig";
    if val.as_object().is_none() {
        return Err(DoeError::ParseError(
            "AnalysisConfig must be a JSON object".into(),
        ));
    }
    let response_index = require_usize(val, "response_index", ctx)?;
    let transform = match val.get("transform") {
        None | Some(JsonValue::Null) => TransformSpec::None,
        Some(tv) => transform_spec_from_json(tv)?,
    };
    let raw_terms = require_field(val, "terms", ctx)?.as_array().ok_or_else(|| {
        DoeError::ParseError("Field 'terms' in AnalysisConfig must be an array".into())
    })?;
    let mut terms = Vec::with_capacity(raw_terms.len());
    for (i, tv) in raw_terms.iter().enumerate() {
        terms.push(model_term_from_json(tv, i)?);
    }
    let include_blocks = optional_bool(val, "include_blocks", true)?;
    let include_curvature = optional_bool(val, "include_curvature", false)?;
    let ss_type = match val.get("ss_type") {
        None | Some(JsonValue::Null) => SumOfSquaresType::TypeIII,
        Some(v) => {
            let s = v.as_str().ok_or_else(|| {
                DoeError::ParseError("Field 'ss_type' in AnalysisConfig must be a string".into())
            })?;
            ss_type_from_str(s)?
        }
    };
    let alpha = optional_f64(val, "alpha", 0.05)?;
    if !(alpha > 0.0 && alpha < 1.0) {
        return Err(DoeError::ParseError(format!(
            "AnalysisConfig alpha ({}) must be in (0, 1)",
            alpha
        )));
    }

    Ok(AnalysisConfig {
        response_index,
        transform,
        terms,
        include_blocks,
        include_curvature,
        ss_type,
        alpha,
    })
}

/// Serialize a `.doex` project document containing format version `"1.0"`,
/// the `DesignTable`, and optional `AnalysisConfig` entries.
pub fn save_doex_string(table: &DesignTable, analyses: &[AnalysisConfig]) -> String {
    let root = JsonValue::Object(vec![
        ("format".to_string(), JsonValue::from("luminadoe")),
        ("version".to_string(), JsonValue::from(DOEX_FORMAT_VERSION)),
        ("design".to_string(), design_table_to_json(table)),
        (
            "analyses".to_string(),
            JsonValue::Array(analyses.iter().map(analysis_config_to_json).collect()),
        ),
    ]);
    to_json_pretty(&root)
}

/// Deserialize a `.doex` project JSON string into a `DoexProject`.
pub fn load_doex_string(input: &str) -> DoeResult<DoexProject> {
    let root = parse_json(input)?;
    if root.as_object().is_none() {
        return Err(DoeError::ParseError(
            "DOEX document root must be a JSON object".into(),
        ));
    }

    let version = match root.get("version").or_else(|| root.get("format_version")) {
        Some(v) => {
            let s = v.as_str().ok_or_else(|| {
                DoeError::ParseError("DOEX 'version' field must be a string".into())
            })?;
            let major = s.split('.').next().unwrap_or("");
            if major != "1" {
                return Err(DoeError::ParseError(format!(
                    "Unsupported DOEX format version '{}'",
                    s
                )));
            }
            s.to_string()
        }
        None => {
            return Err(DoeError::ParseError(
                "Missing required 'version' field in DOEX document".into(),
            ));
        }
    };

    let design_val = root.get("design").ok_or_else(|| {
        DoeError::ParseError("Missing required 'design' field in DOEX document".into())
    })?;
    let design = design_table_from_json(design_val)?;

    let analyses = match root.get("analyses") {
        None | Some(JsonValue::Null) => Vec::new(),
        Some(v) => {
            let arr = v.as_array().ok_or_else(|| {
                DoeError::ParseError("DOEX 'analyses' field must be an array".into())
            })?;
            let mut list = Vec::with_capacity(arr.len());
            for item in arr {
                list.push(analysis_config_from_json(item)?);
            }
            list
        }
    };

    Ok(DoexProject {
        version,
        design,
        analyses,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_roundtrip_primitives_and_escapes() {
        let val = JsonValue::Object(vec![
            ("null_val".into(), JsonValue::Null),
            ("nan_val".into(), JsonValue::Number(f64::NAN)),
            ("inf_val".into(), JsonValue::Number(f64::INFINITY)),
            ("neg_zero".into(), JsonValue::Number(-0.0)),
            ("bool_t".into(), JsonValue::Bool(true)),
            ("bool_f".into(), JsonValue::Bool(false)),
            ("num".into(), JsonValue::Number(-123.456e-2)),
            (
                "str".into(),
                JsonValue::String("line1\n\"quoted\"\\tab\t\u{0008}\u{000C}\u{0001}😀".into()),
            ),
            (
                "arr".into(),
                JsonValue::Array(vec![JsonValue::Number(1.0), JsonValue::Array(vec![])]),
            ),
            ("empty_obj".into(), JsonValue::Object(vec![])),
        ]);

        let compact = to_json_string(&val);
        let parsed = parse_json(&compact).expect("compact parse");
        assert!(parsed.get("nan_val").unwrap().is_null());
        assert!(parsed.get("inf_val").unwrap().is_null());
        assert_eq!(parsed.get("neg_zero").unwrap().as_f64(), Some(0.0));
        assert_eq!(parsed.get("bool_t").unwrap().as_bool(), Some(true));
        assert_eq!(parsed.get("bool_f").unwrap().as_bool(), Some(false));
        assert!((parsed.get("num").unwrap().as_f64().unwrap() - (-1.23456)).abs() < 1e-12);
        assert_eq!(
            parsed.get("str").unwrap().as_str(),
            Some("line1\n\"quoted\"\\tab\t\u{0008}\u{000C}\u{0001}😀")
        );

        let pretty = to_json_pretty(&val);
        let parsed_pretty = parse_json(&pretty).expect("pretty parse");
        assert_eq!(parsed, parsed_pretty);
    }

    #[test]
    fn json_parser_surrogate_pairs_and_errors() {
        let emoji = parse_json(r#""\uD83D\uDE00""#).unwrap();
        assert_eq!(emoji.as_str(), Some("😀"));

        let slash = parse_json(r#""a\/b""#).unwrap();
        assert_eq!(slash.as_str(), Some("a/b"));

        // Invalid cases
        assert!(parse_json("").is_err());
        assert!(parse_json("01").is_err());
        assert!(parse_json("1.").is_err());
        assert!(parse_json("1e+").is_err());
        assert!(parse_json("[1, 2,]").is_err());
        assert!(parse_json(r#"{"a": 1,}"#).is_err());
        assert!(parse_json(r#""\uD83D""#).is_err());
        assert!(parse_json(r#""\uDC00""#).is_err());
        assert!(parse_json("true false").is_err());
        assert!(parse_json("\"\n\"").is_err());
    }

    #[test]
    fn doex_roundtrip_full() {
        let table = DesignTable {
            name: "Chemical Process CCD".into(),
            kind: DesignKind::CentralComposite,
            factors: vec![
                FactorDef::numeric("A", "Time", "min", 80.0, 90.0),
                FactorDef::categoric(
                    "B",
                    "Catalyst",
                    "",
                    vec!["Alpha".into(), "Beta".into()],
                ),
            ],
            responses: vec![
                ResponseDef::new("R1", "Yield", "%"),
                ResponseDef::new("R2", "Viscosity", "cP"),
            ],
            rows: vec![
                RunRow {
                    std_order: 1,
                    run_order: 2,
                    block: 1,
                    point_type: PointType::Factorial,
                    factors: vec![
                        FactorValue::Numeric(80.0),
                        FactorValue::Categoric("Alpha".into()),
                    ],
                    responses: vec![Some(76.5), None],
                    ignored: false,
                    note: "baseline".into(),
                },
                RunRow {
                    std_order: 2,
                    run_order: 1,
                    block: 2,
                    point_type: PointType::Center,
                    factors: vec![
                        FactorValue::Numeric(85.0),
                        FactorValue::Categoric("Beta".into()),
                    ],
                    responses: vec![Some(81.2), Some(62.5)],
                    ignored: true,
                    note: "outlier".into(),
                },
            ],
            notes: "Pilot batch".into(),
        };

        let transforms = [
            TransformSpec::None,
            TransformSpec::Sqrt { k: 0.5 },
            TransformSpec::NaturalLog { k: 1.0 },
            TransformSpec::Log10 { k: 0.0 },
            TransformSpec::InverseSqrt { k: 2.0 },
            TransformSpec::Inverse { k: 0.0 },
            TransformSpec::Power { lambda: 0.3, k: 1.5 },
            TransformSpec::Logit {
                lower: 0.0,
                upper: 100.0,
            },
            TransformSpec::ArcSinSqrt { k: 0.0 },
        ];

        let analyses: Vec<AnalysisConfig> = transforms
            .iter()
            .enumerate()
            .map(|(i, &tr)| AnalysisConfig {
                response_index: i % 2,
                transform: tr,
                terms: vec![
                    ModelTerm::main(0),
                    ModelTerm::main(1),
                    ModelTerm::interaction2(0, 1),
                    ModelTerm::quadratic(0),
                ],
                include_blocks: i % 2 == 0,
                include_curvature: i % 2 == 1,
                ss_type: match i % 3 {
                    0 => SumOfSquaresType::TypeI,
                    1 => SumOfSquaresType::TypeII,
                    _ => SumOfSquaresType::TypeIII,
                },
                alpha: 0.05,
            })
            .collect();

        let serialized = save_doex_string(&table, &analyses);
        let loaded = load_doex_string(&serialized).expect("load .doex");
        assert_eq!(loaded.version, "1.0");
        assert_eq!(loaded.design, table);
        assert_eq!(loaded.analyses, analyses);
    }

    #[test]
    fn doex_optional_analyses_omitted() {
        let table = DesignTable {
            name: "Minimal".into(),
            kind: DesignKind::HistoricalData,
            factors: vec![FactorDef::numeric("A", "X", "", 0.0, 1.0)],
            responses: vec![],
            rows: vec![RunRow {
                std_order: 1,
                run_order: 1,
                block: 1,
                point_type: PointType::Custom,
                factors: vec![FactorValue::Numeric(0.5)],
                responses: vec![],
                ignored: false,
                note: String::new(),
            }],
            notes: String::new(),
        };
        let raw = JsonValue::Object(vec![
            ("version".into(), JsonValue::from("1.0")),
            ("design".into(), design_table_to_json(&table)),
        ])
        .to_json_string();
        let loaded = load_doex_string(&raw).expect("load without analyses");
        assert!(loaded.analyses.is_empty());
        assert_eq!(loaded.design, table);
    }

    #[test]
    fn json_edge_cases_utf8_depth_and_doex_errors() {
        // Malformed \u escape landing inside multi-byte UTF-8 must error, never panic
        assert!(parse_json("\"\\u1😀\"").is_err());
        assert!(parse_json("1e1000").is_err());

        // Deep nesting beyond limit returns ParseError cleanly
        let deep = format!("{}{}", "[".repeat(300), "]".repeat(300));
        assert!(matches!(parse_json(&deep), Err(DoeError::ParseError(_))));

        // Unsupported .doex major version
        let bad_ver = r#"{"version": "2.0", "design": {}}"#;
        assert!(matches!(load_doex_string(bad_ver), Err(DoeError::ParseError(_))));

        // Missing design field
        let no_design = r#"{"version": "1.0"}"#;
        assert!(matches!(load_doex_string(no_design), Err(DoeError::ParseError(_))));
    }

    #[test]
    fn ryu_and_eisel_lemire_bit_exact_roundtrip_stress() {
        let mut samples: Vec<f64> = vec![
            0.0,
            -0.0,
            1.0,
            -1.0,
            0.1,
            0.2,
            0.3,
            1.0 / 3.0,
            -1.0 / 3.0,
            std::f64::consts::PI,
            -std::f64::consts::E,
            f64::MIN_POSITIVE,
            -f64::MIN_POSITIVE,
            f64::MAX,
            f64::MIN,
            f64::EPSILON,
            f64::from_bits(1),                    // smallest positive subnormal (5e-324)
            f64::from_bits((1u64 << 52) - 1),     // largest positive subnormal
            9_007_199_254_740_991.0,              // 2^53 - 1
            -9_007_199_254_740_991.0,
            9_007_199_254_740_992.0,              // 2^53
            1.0000000000000002,
            0.9999999999999999,
            1e-4,
            9.999999999999999e-5,
            1e15,
            1e16,
            1e23,
            1e-23,
        ];
        for exp in -323..=308 {
            for m in [1u64, 2, 3, 5, 7, 9, 123_456_789_012_345] {
                if let Ok(v) = format!("{m}e{exp}").parse::<f64>() {
                    if v.is_finite() {
                        samples.push(v);
                        samples.push(-v);
                    }
                }
            }
        }
        let mut rng: u64 = 0xCAFE_BABE_DEAD_BEEF;
        for _ in 0..10_000 {
            rng ^= rng << 13;
            rng ^= rng >> 7;
            rng ^= rng << 17;
            if ((rng >> 52) & 0x7FF) == 0x7FF {
                continue;
            }
            let v = f64::from_bits(rng);
            if v.is_finite() {
                samples.push(v);
            }
        }

        let mut buf = String::with_capacity(64);
        for &orig in &samples {
            buf.clear();
            write_f64_fast(orig, &mut buf);
            let parsed_std: f64 = buf
                .parse()
                .unwrap_or_else(|e| panic!("Ryū emitted invalid float '{buf}' for {orig:?}: {e}"));
            let parsed_json = parse_json(&buf)
                .unwrap_or_else(|e| panic!("parse_json failed on '{buf}' for {orig:?}: {e}"))
                .as_f64()
                .unwrap();

            let expected_bits = if orig == 0.0 { 0.0_f64.to_bits() } else { orig.to_bits() };
            assert_eq!(
                parsed_std.to_bits(),
                expected_bits,
                "Ryū std::parse roundtrip mismatch for {orig:?}: emitted '{buf}'"
            );
            assert_eq!(
                parsed_json.to_bits(),
                expected_bits,
                "parse_json roundtrip mismatch for {orig:?}: emitted '{buf}'"
            );
        }

        // Verify parse_json matches str::parse::<f64>() bit-for-bit on tricky decimal strings
        for s in [
            "0",
            "-0",
            "0.0",
            "-0.0",
            "0.00000000000000000000001",
            "0.000000000000000000000000000000000000000001",
            "1.7976931348623157e308",
            "2.2250738585072014e-308",
            "2.2250738585072009e-308",
            "5e-324",
            "1234567890123456789",
            "123456789012345678901234567890",
            "0.8118365279035231",
            "-1.8463195062707929",
            "0.5",
            "0.25",
            "1e-308",
            "0e1000000",
        ] {
            let std_val: f64 = s.parse().unwrap();
            let json_val = parse_json(s).unwrap().as_f64().unwrap();
            assert_eq!(
                json_val.to_bits(),
                std_val.to_bits(),
                "parse_json vs std::parse bit mismatch for '{s}'"
            );
        }
    }

    #[test]
    fn doex_roundtrip_dsd_and_d_optimal() {
        let dsd = crate::designs::samples::dsd_bioprocess_screening();
        let json_dsd = save_doex_string(&dsd, &[]);
        let proj_dsd = load_doex_string(&json_dsd).expect("import DSD .doex");
        assert_eq!(proj_dsd.design.kind, DesignKind::DefinitiveScreening);
        assert_eq!(proj_dsd.design, dsd);

        let dopt_cfg = crate::designs::DOptimalConfig::new(
            vec![
                FactorDef::numeric("A", "Temp", "C", 20.0, 80.0),
                FactorDef::numeric("B", "Time", "min", 5.0, 25.0),
            ],
            vec![ResponseDef::new("R1", "Yield", "%")],
            crate::types::ModelOrder::Quadratic,
            9,
        );
        let dopt = crate::designs::generate_d_optimal(&dopt_cfg).expect("generate DOptimal");
        let json_dopt = save_doex_string(&dopt, &[]);
        let proj_dopt = load_doex_string(&json_dopt).expect("import DOptimal .doex");
        assert_eq!(proj_dopt.design.kind, DesignKind::DOptimal);
        assert_eq!(proj_dopt.design, dopt);
    }
}

#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! `minecraft_save`: Pure-Rust, bounded read-only decoding of Minecraft Bedrock and Java save
//! artifacts (`minecraft.save.world-facts`).
//!
//! # Purpose & Safety Invariants
//! - Ports the `xtask` save decoders (`options.txt`, `stats/<uuid>.json`, `advancements/<uuid>.json`,
//!   Java Big-Endian gzip `level.dat`) into `maelstrom-platform` and adds Bedrock Little-Endian
//!   uncompressed `level.dat` (`[storage_version: u32_le, payload_len: u32_le]` + LE NBT), closing
//!   the `minecraft/world-facts` Marionette gap (`docs/MARIONETTE_BACKEND_20261206.md`).
//! - Performs zero process access, zero network traffic, zero game input, and zero save writes.
//! - Fails closed on `MAX_NBT_BYTES` (`8 MiB`), `MAX_NBT_DEPTH` (`32`), `MAX_NBT_NODES` (`10,000`),
//!   corrupt gzip CRC-32/ISIZE, unknown NBT tags, duplicate keys, malformed UTF-8, and trailing bytes.

use std::collections::BTreeMap;

use maelstrom_core::data_service::{
    CallSpec, Capability, CapabilityProvider, DataTopic, ModuleRegistry,
};
use maelstrom_core::logical_contract::{AttachmentPlane, LogicalKey, LogicalValue, Observation};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[CallSpec {
        capability: "minecraft.save.world-facts",
        inputs: &[
            "level-dat-bytes",
            "options-text",
            "stats-json",
            "advancements-json",
        ],
        outputs: &["level-summary", "stats", "advancements", "key-bindings"],
        subscribes: &[DataTopic::Context, DataTopic::Knowledge],
        publishes: &[DataTopic::Context],
    }],
    calls: &[
        "platform.input.keybind-import",
        "core.contract.logical-blackboard",
    ],
};

/// Maximum decompressed NBT bytes accepted from one stream (`8 MiB`).
pub const MAX_NBT_BYTES: usize = 8 * 1024 * 1024;
/// Maximum NBT recursion depth; compound/list nesting beyond this is rejected.
pub const MAX_NBT_DEPTH: u32 = 32;
/// Maximum NBT values retained from one document.
pub const MAX_NBT_NODES: usize = 10_000;
/// Maximum UTF-8 bytes in one NBT string (`4096`).
pub const MAX_NBT_STRING_BYTES: usize = 4096;
/// Maximum elements in one NBT array or list (`65,536`).
pub const MAX_NBT_ELEMENTS: usize = 65_536;
/// Maximum advancement entries retained from one JSON document.
pub const MAX_ADVANCEMENTS: usize = 10_000;
/// Maximum criteria names retained per advancement.
pub const MAX_CRITERIA: usize = 64;

const TAG_END: u8 = 0;
const TAG_BYTE: u8 = 1;
const TAG_SHORT: u8 = 2;
const TAG_INT: u8 = 3;
const TAG_LONG: u8 = 4;
const TAG_FLOAT: u8 = 5;
const TAG_DOUBLE: u8 = 6;
const TAG_BYTE_ARRAY: u8 = 7;
const TAG_STRING: u8 = 8;
const TAG_LIST: u8 = 9;
const TAG_COMPOUND: u8 = 10;
const TAG_INT_ARRAY: u8 = 11;
const TAG_LONG_ARRAY: u8 = 12;

/// Endianness of binary NBT scalars (`Big` for Java Edition, `Little` for Bedrock Edition).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NbtEndian {
    /// Java Edition Big-Endian NBT.
    Big,
    /// Bedrock Edition Little-Endian disk NBT.
    Little,
}

/// One decoded NBT value.
#[derive(Debug, Clone, PartialEq)]
pub enum NbtValue {
    /// 8-bit signed integer (`TAG_Byte`).
    Byte(i8),
    /// 16-bit signed integer (`TAG_Short`).
    Short(i16),
    /// 32-bit signed integer (`TAG_Int`).
    Int(i32),
    /// 64-bit signed integer (`TAG_Long`).
    Long(i64),
    /// 32-bit float (`TAG_Float`).
    Float(f32),
    /// 64-bit float (`TAG_Double`).
    Double(f64),
    /// Raw byte array (`TAG_Byte_Array`).
    ByteArray(Vec<u8>),
    /// UTF-8 string (`TAG_String`).
    String(String),
    /// Homogeneous tag list (`TAG_List`).
    List(Vec<NbtValue>),
    /// Named compound map (`TAG_Compound`).
    Compound(BTreeMap<String, NbtValue>),
    /// 32-bit signed integer array (`TAG_Int_Array`).
    IntArray(Vec<i32>),
    /// 64-bit signed integer array (`TAG_Long_Array`).
    LongArray(Vec<i64>),
}

impl NbtValue {
    /// Borrows the underlying map when this value is [`NbtValue::Compound`].
    pub fn as_compound(&self) -> Option<&BTreeMap<String, NbtValue>> {
        match self {
            Self::Compound(map) => Some(map),
            _ => None,
        }
    }
}

struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
    depth: u32,
    nodes: usize,
    endian: NbtEndian,
}

impl<'a> Reader<'a> {
    fn take(&mut self, len: usize) -> Result<&'a [u8], String> {
        let end = self.pos.checked_add(len).ok_or("nbt-length-overflow")?;
        let slice = self.data.get(self.pos..end).ok_or("nbt-truncated")?;
        self.pos = end;
        Ok(slice)
    }

    fn u8(&mut self) -> Result<u8, String> {
        Ok(self.take(1)?[0])
    }

    fn u16(&mut self) -> Result<u16, String> {
        let b = self.take(2)?;
        Ok(match self.endian {
            NbtEndian::Big => u16::from_be_bytes([b[0], b[1]]),
            NbtEndian::Little => u16::from_le_bytes([b[0], b[1]]),
        })
    }

    fn i16(&mut self) -> Result<i16, String> {
        let b = self.take(2)?;
        Ok(match self.endian {
            NbtEndian::Big => i16::from_be_bytes([b[0], b[1]]),
            NbtEndian::Little => i16::from_le_bytes([b[0], b[1]]),
        })
    }

    fn i32(&mut self) -> Result<i32, String> {
        let b = self.take(4)?;
        let arr = [b[0], b[1], b[2], b[3]];
        Ok(match self.endian {
            NbtEndian::Big => i32::from_be_bytes(arr),
            NbtEndian::Little => i32::from_le_bytes(arr),
        })
    }

    fn i64(&mut self) -> Result<i64, String> {
        let b = self.take(8)?;
        let arr = [b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]];
        Ok(match self.endian {
            NbtEndian::Big => i64::from_be_bytes(arr),
            NbtEndian::Little => i64::from_le_bytes(arr),
        })
    }

    fn f32(&mut self) -> Result<f32, String> {
        let b = self.take(4)?;
        let arr = [b[0], b[1], b[2], b[3]];
        Ok(match self.endian {
            NbtEndian::Big => f32::from_be_bytes(arr),
            NbtEndian::Little => f32::from_le_bytes(arr),
        })
    }

    fn f64(&mut self) -> Result<f64, String> {
        let b = self.take(8)?;
        let arr = [b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]];
        Ok(match self.endian {
            NbtEndian::Big => f64::from_be_bytes(arr),
            NbtEndian::Little => f64::from_le_bytes(arr),
        })
    }

    fn string(&mut self) -> Result<String, String> {
        let len = self.u16()? as usize;
        if len > MAX_NBT_STRING_BYTES {
            return Err(format!("nbt-string-too-long:{len}@{}", self.pos - 2));
        }
        let raw = self.take(len)?;
        String::from_utf8(raw.to_vec()).map_err(|_| "nbt-string-not-utf8".into())
    }

    fn node(&mut self) -> Result<(), String> {
        self.nodes += 1;
        if self.nodes > MAX_NBT_NODES {
            return Err("nbt-node-budget".into());
        }
        Ok(())
    }

    fn array_len(&mut self) -> Result<usize, String> {
        let len = self.i32()?;
        let len = usize::try_from(len).map_err(|_| "nbt-bad-array-length")?;
        if len > MAX_NBT_ELEMENTS {
            return Err("nbt-array-too-long".into());
        }
        Ok(len)
    }

    fn payload(&mut self, tag: u8) -> Result<NbtValue, String> {
        self.node()?;
        match tag {
            TAG_BYTE => Ok(NbtValue::Byte(self.take(1)?[0] as i8)),
            TAG_SHORT => Ok(NbtValue::Short(self.i16()?)),
            TAG_INT => Ok(NbtValue::Int(self.i32()?)),
            TAG_LONG => Ok(NbtValue::Long(self.i64()?)),
            TAG_FLOAT => Ok(NbtValue::Float(self.f32()?)),
            TAG_DOUBLE => Ok(NbtValue::Double(self.f64()?)),
            TAG_STRING => Ok(NbtValue::String(self.string()?)),
            TAG_BYTE_ARRAY => {
                let len = self.array_len()?;
                Ok(NbtValue::ByteArray(self.take(len)?.to_vec()))
            }
            TAG_INT_ARRAY => {
                let len = self.array_len()?;
                let mut out = Vec::with_capacity(len.min(1024));
                for _ in 0..len {
                    out.push(self.i32()?);
                }
                Ok(NbtValue::IntArray(out))
            }
            TAG_LONG_ARRAY => {
                let len = self.array_len()?;
                let mut out = Vec::with_capacity(len.min(1024));
                for _ in 0..len {
                    out.push(self.i64()?);
                }
                Ok(NbtValue::LongArray(out))
            }
            TAG_LIST => {
                let element_tag = self.u8()?;
                let len = self.array_len()?;
                if self.depth + 1 > MAX_NBT_DEPTH {
                    return Err("nbt-depth".into());
                }
                self.depth += 1;
                let mut out = Vec::with_capacity(len.min(1024));
                for _ in 0..len {
                    if element_tag == TAG_END {
                        return Err("nbt-list-end-element".into());
                    }
                    out.push(self.payload(element_tag)?);
                }
                self.depth -= 1;
                Ok(NbtValue::List(out))
            }
            TAG_COMPOUND => {
                if self.depth + 1 > MAX_NBT_DEPTH {
                    return Err("nbt-depth".into());
                }
                self.depth += 1;
                let mut map = BTreeMap::new();
                loop {
                    let id = self.u8()?;
                    if id == TAG_END {
                        break;
                    }
                    let name = self.string()?;
                    let value = self.payload(id)?;
                    if map.insert(name, value).is_some() {
                        return Err("nbt-duplicate-key".into());
                    }
                }
                self.depth -= 1;
                Ok(NbtValue::Compound(map))
            }
            _ => Err("nbt-unknown-tag".into()),
        }
    }
}

/// Parses one uncompressed named NBT document with explicit `endian`. Rejects trailing bytes.
pub fn parse_nbt_with_endian(data: &[u8], endian: NbtEndian) -> Result<NbtValue, String> {
    if data.len() > MAX_NBT_BYTES {
        return Err("nbt-inflate-budget".into());
    }
    let mut reader = Reader {
        data,
        pos: 0,
        depth: 0,
        nodes: 0,
        endian,
    };
    let tag = reader.u8()?;
    let _root_name = reader.string()?;
    if tag != TAG_COMPOUND {
        return Err("nbt-root-not-compound".into());
    }
    let value = reader.payload(TAG_COMPOUND)?;
    if reader.pos != data.len() {
        return Err("nbt-trailing-bytes".into());
    }
    Ok(value)
}

/// Parses one uncompressed Java Big-Endian named NBT document.
pub fn parse_nbt(data: &[u8]) -> Result<NbtValue, String> {
    parse_nbt_with_endian(data, NbtEndian::Big)
}

/// Parses a Bedrock Edition `level.dat` buffer (`[storage_version: u32_le, payload_len: u32_le]`
/// followed by `payload_len` bytes of uncompressed Little-Endian NBT).
pub fn parse_bedrock_level_dat(raw: &[u8]) -> Result<(u32, NbtValue), String> {
    if raw.len() < 8 {
        return Err("bedrock-level-dat-truncated-header".into());
    }
    let storage_version = u32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]);
    let payload_len = u32::from_le_bytes([raw[4], raw[5], raw[6], raw[7]]) as usize;
    if payload_len > MAX_NBT_BYTES {
        return Err("nbt-inflate-budget".into());
    }
    let body = raw
        .get(8..)
        .ok_or_else(|| "bedrock-level-dat-missing-body".to_string())?;
    if body.len() != payload_len {
        return Err(format!(
            "bedrock-level-dat-length-mismatch:header={payload_len},actual={}",
            body.len()
        ));
    }
    let nbt = parse_nbt_with_endian(body, NbtEndian::Little)?;
    Ok((storage_version, nbt))
}

// --- Pure-Rust bounded RFC 1952 gzip + RFC 1951 DEFLATE inflater (`<= MAX_NBT_BYTES`) ---

fn crc32_ieee(bytes: &[u8]) -> u32 {
    let mut crc: u32 = 0xFFFF_FFFF;
    for &b in bytes {
        crc ^= u32::from(b);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

struct BitStream<'a> {
    src: &'a [u8],
    byte_pos: usize,
    bit_buf: u64,
    bit_cnt: u8,
}

impl<'a> BitStream<'a> {
    fn new(src: &'a [u8]) -> Self {
        Self {
            src,
            byte_pos: 0,
            bit_buf: 0,
            bit_cnt: 0,
        }
    }

    fn ensure(&mut self, n: u8) -> Result<(), String> {
        while self.bit_cnt < n {
            let b = *self.src.get(self.byte_pos).ok_or("deflate-truncated")?;
            self.byte_pos += 1;
            self.bit_buf |= u64::from(b) << self.bit_cnt;
            self.bit_cnt += 8;
        }
        Ok(())
    }

    fn peek(&mut self, n: u8) -> Result<u32, String> {
        self.ensure(n)?;
        Ok((self.bit_buf & ((1u64 << n) - 1)) as u32)
    }

    fn drop_bits(&mut self, n: u8) {
        self.bit_buf >>= n;
        self.bit_cnt -= n;
    }

    fn read_bits(&mut self, n: u8) -> Result<u32, String> {
        if n == 0 {
            return Ok(0);
        }
        let v = self.peek(n)?;
        self.drop_bits(n);
        Ok(v)
    }

    fn align_byte(&mut self) {
        let rem = self.bit_cnt % 8;
        if rem != 0 {
            self.drop_bits(rem);
        }
    }

    fn read_aligned_bytes(&mut self, len: usize) -> Result<&'a [u8], String> {
        self.align_byte();
        let buffered_bytes = (self.bit_cnt / 8) as usize;
        self.byte_pos = self
            .byte_pos
            .checked_sub(buffered_bytes)
            .ok_or("deflate-align-underflow")?;
        self.bit_buf = 0;
        self.bit_cnt = 0;
        let end = self
            .byte_pos
            .checked_add(len)
            .ok_or("deflate-len-overflow")?;
        let slice = self
            .src
            .get(self.byte_pos..end)
            .ok_or("deflate-stored-truncated")?;
        self.byte_pos = end;
        Ok(slice)
    }

    fn consumed_bytes(&self) -> usize {
        self.byte_pos.saturating_sub((self.bit_cnt / 8) as usize)
    }
}

/// Canonical Huffman decoder using bit-length counts (`1..=15` bits per RFC 1951).
struct HuffmanTable {
    counts: [u16; 16],
    symbols: Vec<u16>,
    max_bits: u8,
}

impl HuffmanTable {
    fn build(lengths: &[u8]) -> Result<Self, String> {
        let mut counts = [0u16; 16];
        let mut max_bits = 0u8;
        for &l in lengths {
            if l > 15 {
                return Err("deflate-code-len-gt-15".into());
            }
            if l > 0 {
                counts[l as usize] = counts[l as usize].saturating_add(1);
                if l > max_bits {
                    max_bits = l;
                }
            }
        }
        let mut offsets = [0usize; 16];
        let mut total = 0usize;
        let mut code = 0u32;
        for bits in 1..=15usize {
            code = (code + u32::from(counts[bits - 1])) << 1;
            if code.saturating_add(u32::from(counts[bits])) > (1u32 << bits) {
                return Err("deflate-oversubscribed-huffman".into());
            }
            offsets[bits] = total;
            total += counts[bits] as usize;
        }
        let mut symbols = vec![0u16; total];
        for (sym, &l) in lengths.iter().enumerate() {
            if l > 0 {
                let idx = offsets[l as usize];
                offsets[l as usize] += 1;
                symbols[idx] = sym as u16;
            }
        }
        Ok(Self {
            counts,
            symbols,
            max_bits,
        })
    }

    fn decode(&self, bs: &mut BitStream<'_>) -> Result<u16, String> {
        if self.max_bits == 0 {
            return Err("deflate-empty-huffman".into());
        }
        let mut code = 0i32;
        let mut first = 0i32;
        let mut index = 0usize;
        for len in 1..=self.max_bits {
            code |= bs.read_bits(1)? as i32;
            let count = i32::from(self.counts[len as usize]);
            if code - count < first {
                return self
                    .symbols
                    .get(index + (code - first) as usize)
                    .copied()
                    .ok_or_else(|| "deflate-symbol-oob".into());
            }
            index += count as usize;
            first = (first + count) << 1;
            code <<= 1;
        }
        Err("deflate-invalid-huffman-code".into())
    }
}

fn fixed_tables() -> Result<(HuffmanTable, HuffmanTable), String> {
    let mut lit = vec![0u8; 288];
    lit[0..144].fill(8);
    lit[144..256].fill(9);
    lit[256..280].fill(7);
    lit[280..288].fill(8);
    let dist = vec![5u8; 32];
    Ok((HuffmanTable::build(&lit)?, HuffmanTable::build(&dist)?))
}

fn dynamic_tables(bs: &mut BitStream<'_>) -> Result<(HuffmanTable, HuffmanTable), String> {
    const CL_ORDER: [usize; 19] = [
        16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
    ];
    let hlit = bs.read_bits(5)? as usize + 257;
    let hdist = bs.read_bits(5)? as usize + 1;
    let hclen = bs.read_bits(4)? as usize + 4;
    if hlit > 286 || hdist > 30 {
        return Err("deflate-bad-hlit-hdist".into());
    }
    let mut cl_lens = [0u8; 19];
    for i in 0..hclen {
        cl_lens[CL_ORDER[i]] = bs.read_bits(3)? as u8;
    }
    let cl_table = HuffmanTable::build(&cl_lens)?;
    let mut all_lens = Vec::with_capacity(hlit + hdist);
    while all_lens.len() < hlit + hdist {
        let sym = cl_table.decode(bs)?;
        match sym {
            0..=15 => all_lens.push(sym as u8),
            16 => {
                let prev = *all_lens.last().ok_or("deflate-repeat-no-prev")?;
                let rep = bs.read_bits(2)? as usize + 3;
                all_lens.extend(std::iter::repeat_n(prev, rep));
            }
            17 => {
                let rep = bs.read_bits(3)? as usize + 3;
                all_lens.extend(std::iter::repeat_n(0u8, rep));
            }
            18 => {
                let rep = bs.read_bits(7)? as usize + 11;
                all_lens.extend(std::iter::repeat_n(0u8, rep));
            }
            _ => return Err("deflate-bad-cl-sym".into()),
        }
        if all_lens.len() > hlit + hdist {
            return Err("deflate-cl-overflow".into());
        }
    }
    let lit_table = HuffmanTable::build(&all_lens[..hlit])?;
    let dist_table = HuffmanTable::build(&all_lens[hlit..])?;
    Ok((lit_table, dist_table))
}

fn inflate_deflate_bounded(src: &[u8], max_out: usize) -> Result<(Vec<u8>, usize), String> {
    const LEN_BASE: [usize; 29] = [
        3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115,
        131, 163, 195, 227, 258,
    ];
    const LEN_EXTRA: [u8; 29] = [
        0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
    ];
    const DIST_BASE: [usize; 30] = [
        1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
        2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
    ];
    const DIST_EXTRA: [u8; 30] = [
        0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12,
        13, 13,
    ];

    let mut bs = BitStream::new(src);
    let mut out = Vec::new();
    loop {
        let bfinal = bs.read_bits(1)?;
        let btype = bs.read_bits(2)?;
        match btype {
            0 => {
                let hdr = bs.read_aligned_bytes(4)?;
                let len = u16::from_le_bytes([hdr[0], hdr[1]]) as usize;
                let nlen = u16::from_le_bytes([hdr[2], hdr[3]]);
                if (len as u16) != !nlen {
                    return Err("deflate-stored-nlen-mismatch".into());
                }
                if out.len().saturating_add(len) > max_out {
                    return Err("nbt-inflate-budget".into());
                }
                let data = bs.read_aligned_bytes(len)?;
                out.extend_from_slice(data);
            }
            1 | 2 => {
                let (lit_tbl, dist_tbl) = if btype == 1 {
                    fixed_tables()?
                } else {
                    dynamic_tables(&mut bs)?
                };
                loop {
                    let sym = lit_tbl.decode(&mut bs)? as usize;
                    if sym < 256 {
                        if out.len() >= max_out {
                            return Err("nbt-inflate-budget".into());
                        }
                        out.push(sym as u8);
                    } else if sym == 256 {
                        break;
                    } else if sym <= 285 {
                        let l_idx = sym - 257;
                        let length = LEN_BASE[l_idx] + bs.read_bits(LEN_EXTRA[l_idx])? as usize;
                        if out.len().saturating_add(length) > max_out {
                            return Err("nbt-inflate-budget".into());
                        }
                        let d_sym = dist_tbl.decode(&mut bs)? as usize;
                        if d_sym >= 30 {
                            return Err("deflate-bad-dist-sym".into());
                        }
                        let dist = DIST_BASE[d_sym] + bs.read_bits(DIST_EXTRA[d_sym])? as usize;
                        if dist == 0 || dist > out.len() {
                            return Err("deflate-dist-oob".into());
                        }
                        for _ in 0..length {
                            let b = out[out.len() - dist];
                            out.push(b);
                        }
                    } else {
                        return Err("deflate-bad-lit-sym".into());
                    }
                }
            }
            _ => return Err("deflate-reserved-btype".into()),
        }
        if bfinal == 1 {
            break;
        }
    }
    bs.align_byte();
    Ok((out, bs.consumed_bytes()))
}

/// Inflates a bounded RFC 1952 gzip NBT payload (`<= 8 MiB`) with CRC-32 + ISIZE checks and parses it.
pub fn decode_gzip_nbt(gz: &[u8]) -> Result<NbtValue, String> {
    if gz.len() < 18 || gz[0] != 0x1F || gz[1] != 0x8B || gz[2] != 8 {
        return Err("nbt-inflate-failed".into());
    }
    let flg = gz[3];
    if (flg & 0xE0) != 0 {
        return Err("nbt-inflate-failed".into());
    }
    let mut pos = 10usize;
    if (flg & 0x04) != 0 {
        let xlen = u16::from_le_bytes(
            gz.get(pos..pos + 2)
                .ok_or("nbt-inflate-failed")?
                .try_into()
                .map_err(|_| "nbt-inflate-failed")?,
        ) as usize;
        pos = pos.checked_add(2 + xlen).ok_or("nbt-inflate-failed")?;
    }
    if (flg & 0x08) != 0 {
        let nul = gz
            .get(pos..)
            .ok_or("nbt-inflate-failed")?
            .iter()
            .position(|&b| b == 0)
            .ok_or("nbt-inflate-failed")?;
        pos += nul + 1;
    }
    if (flg & 0x10) != 0 {
        let nul = gz
            .get(pos..)
            .ok_or("nbt-inflate-failed")?
            .iter()
            .position(|&b| b == 0)
            .ok_or("nbt-inflate-failed")?;
        pos += nul + 1;
    }
    if (flg & 0x02) != 0 {
        pos = pos.checked_add(2).ok_or("nbt-inflate-failed")?;
    }
    let deflate_slice = gz.get(pos..).ok_or("nbt-inflate-failed")?;
    let (plain, used) = inflate_deflate_bounded(deflate_slice, MAX_NBT_BYTES)?;
    let trailer = deflate_slice
        .get(used..used.checked_add(8).ok_or("nbt-inflate-failed")?)
        .ok_or("nbt-inflate-failed")?;
    let expected_crc = u32::from_le_bytes([trailer[0], trailer[1], trailer[2], trailer[3]]);
    let expected_isize = u32::from_le_bytes([trailer[4], trailer[5], trailer[6], trailer[7]]);
    if crc32_ieee(&plain) != expected_crc || (plain.len() as u32) != expected_isize {
        return Err("nbt-inflate-failed".into());
    }
    parse_nbt(&plain)
}

/// Auto-detects gzip Java `level.dat` (`1F 8B`), uncompressed Java `level.dat` (`0A ...`), or
/// Bedrock `level.dat` (`[storage_version, payload_len]` + LE `0A ...`) and returns [`LevelSummary`].
pub fn decode_any_level_dat(bytes: &[u8]) -> Result<LevelSummary, String> {
    if bytes.starts_with(&[0x1F, 0x8B]) {
        let nbt = decode_gzip_nbt(bytes)?;
        return level_summary(&nbt);
    }
    if bytes.first() == Some(&TAG_COMPOUND) {
        if let Ok(nbt) = parse_nbt(bytes) {
            return level_summary(&nbt);
        }
    }
    let (_storage_ver, bedrock_nbt) = parse_bedrock_level_dat(bytes)?;
    level_summary(&bedrock_nbt)
}

/// Named player bindings read from Java or Bedrock `options.txt` (`Intent -> Win32 VK code`).
pub fn parse_options(contents: &str) -> BTreeMap<String, u32> {
    crate::keybind_import::parse_minecraft_options(contents)
}

/// Counts and optional `DataVersion` from a plain-JSON `stats/<uuid>.json` export.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct McStats {
    /// Optional Minecraft `DataVersion` integer.
    pub data_version: Option<u64>,
    /// Stat category (`"minecraft:custom"`, etc.) -> metric -> count.
    pub categories: BTreeMap<String, BTreeMap<String, u64>>,
}

/// Parses a Minecraft `stats/<uuid>.json` document.
pub fn parse_stats(raw: &str) -> Result<McStats, String> {
    let doc: Value = serde_json::from_str(raw).map_err(|e| format!("stats-json:{e}"))?;
    let obj = doc.as_object().ok_or("stats-not-object")?;
    let data_version = obj.get("DataVersion").and_then(Value::as_u64);
    let stats = obj
        .get("stats")
        .and_then(Value::as_object)
        .ok_or("stats-missing")?;
    let mut categories = BTreeMap::new();
    for (category, value) in stats {
        let entries = value.as_object().ok_or("stats-category-not-object")?;
        let mut counts = BTreeMap::new();
        for (name, count) in entries {
            let n = count.as_u64().ok_or("stats-count-not-integer")?;
            counts.insert(name.clone(), n);
        }
        categories.insert(category.clone(), counts);
    }
    Ok(McStats {
        data_version,
        categories,
    })
}

/// One completed advancement or recipe from a plain-JSON `advancements/<uuid>.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdvancementFact {
    /// Advancement identifier (`"minecraft:story/mine_stone"`).
    pub id: String,
    /// Sorted completed criteria names.
    pub criteria: Vec<String>,
    /// Timestamp string of the alphabetically first criterion, if recorded.
    pub first_timestamp: Option<String>,
}

/// Parses only `done: true` entries, sorted by id for deterministic reports.
pub fn parse_advancements(raw: &str) -> Result<Vec<AdvancementFact>, String> {
    let doc: Value = serde_json::from_str(raw).map_err(|e| format!("advancements-json:{e}"))?;
    let obj = doc.as_object().ok_or("advancements-not-object")?;
    if obj.len() > MAX_ADVANCEMENTS {
        return Err("advancements-budget".into());
    }
    let mut out = Vec::new();
    for (id, value) in obj {
        if id.len() > MAX_NBT_STRING_BYTES {
            return Err("advancement-id-too-long".into());
        }
        let Some(entry) = value.as_object() else {
            continue;
        };
        if !entry.get("done").and_then(Value::as_bool).unwrap_or(false) {
            continue;
        }
        let mut criteria = Vec::new();
        if let Some(map) = entry.get("criteria").and_then(Value::as_object) {
            if map.len() > MAX_CRITERIA {
                return Err("advancement-criteria-budget".into());
            }
            criteria = map.keys().cloned().collect();
            criteria.sort();
        }
        let first_timestamp = criteria.first().and_then(|key| {
            entry
                .get("criteria")?
                .as_object()?
                .get(key)?
                .as_str()
                .map(str::to_owned)
        });
        out.push(AdvancementFact {
            id: id.clone(),
            criteria,
            first_timestamp,
        });
    }
    out.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(out)
}

/// Level identity read from Java (`Data.{...}`) or Bedrock (top-level `{...}`) `level.dat` NBT.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct LevelSummary {
    /// World display name (`LevelName`).
    pub level_name: Option<String>,
    /// World generator seed (`RandomSeed`).
    pub seed: Option<i64>,
    /// World spawn coordinates `(SpawnX, SpawnY, SpawnZ)`.
    pub spawn: Option<(i32, i32, i32)>,
    /// Version display string (`Version.Name` on Java or `InventoryVersion` on Bedrock).
    pub version_name: Option<String>,
    /// Data/protocol version integer (`Version.Id` on Java).
    pub version_id: Option<i32>,
}

/// Extracts [`LevelSummary`] from either Java (`Data` compound) or Bedrock (top-level compound) NBT.
pub fn level_summary(nbt: &NbtValue) -> Result<LevelSummary, String> {
    let root = nbt.as_compound().ok_or("level-root-not-compound")?;
    let data = match root.get("Data") {
        Some(v) => v.as_compound().ok_or("level-data-not-compound")?,
        None => root,
    };
    let level_name = match data.get("LevelName") {
        Some(NbtValue::String(s)) => Some(s.clone()),
        None => None,
        _ => return Err("level-name-type".into()),
    };
    let seed = match data.get("RandomSeed") {
        Some(NbtValue::Long(v)) => Some(*v),
        None => None,
        _ => return Err("level-seed-type".into()),
    };
    let spawn = match (data.get("SpawnX"), data.get("SpawnY"), data.get("SpawnZ")) {
        (Some(NbtValue::Int(x)), Some(NbtValue::Int(y)), Some(NbtValue::Int(z))) => {
            Some((*x, *y, *z))
        }
        (None, None, None) => None,
        _ => return Err("level-spawn-type".into()),
    };
    let (version_name, version_id) = match data.get("Version").and_then(NbtValue::as_compound) {
        Some(version) => {
            let name = match version.get("Name") {
                Some(NbtValue::String(s)) => Some(s.clone()),
                None => None,
                _ => return Err("level-version-name-type".into()),
            };
            let id = match version.get("Id") {
                Some(NbtValue::Int(v)) => Some(*v),
                None => None,
                _ => return Err("level-version-id-type".into()),
            };
            (name, id)
        }
        None => match data.get("InventoryVersion") {
            Some(NbtValue::String(s)) => (Some(s.clone()), None),
            None => (None, None),
            _ => return Err("level-inventory-version-type".into()),
        },
    };
    Ok(LevelSummary {
        level_name,
        seed,
        spawn,
        version_name,
        version_id,
    })
}

/// Aggregated Minecraft world-facts report returned by [`DecodeMinecraftWorldFacts`].
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct MinecraftWorldFactsReport {
    /// Parsed `level.dat` summary, if `level_dat_bytes` was supplied.
    pub level: Option<LevelSummary>,
    /// Parsed `options.txt` key bindings (`Intent -> Win32 VK code`).
    pub key_bindings: BTreeMap<String, u32>,
    /// Parsed `stats/<uuid>.json`, if supplied.
    pub stats: Option<McStats>,
    /// Parsed completed advancements, if supplied.
    pub advancements: Vec<AdvancementFact>,
}

impl MinecraftWorldFactsReport {
    /// Projects decoded world facts into `Process`-plane [`Observation`]s for [`maelstrom_core::logical_contract::LogicalBlackboard`].
    pub fn to_logical_observations(
        &self,
        epoch_generation: u64,
        timestamp_ns: u64,
    ) -> Result<Vec<Observation>, String> {
        if epoch_generation == 0 {
            return Err("epoch_generation must be >= 1".into());
        }
        let mut out = Vec::new();
        if let Some(ref lvl) = self.level {
            if let Some(ref name) = lvl.level_name {
                out.push(Observation {
                    key: LogicalKey::new("world.level.name")?,
                    value: LogicalValue::Text(name.clone()),
                    timestamp_ns,
                    plane: AttachmentPlane::Process,
                    source: "minecraft.save.world-facts".into(),
                    epoch_generation,
                });
            }
            if let Some(seed) = lvl.seed {
                out.push(Observation {
                    key: LogicalKey::new("world.level.seed")?,
                    value: LogicalValue::Int(seed),
                    timestamp_ns,
                    plane: AttachmentPlane::Process,
                    source: "minecraft.save.world-facts".into(),
                    epoch_generation,
                });
            }
            if let Some((sx, sy, sz)) = lvl.spawn {
                out.push(Observation {
                    key: LogicalKey::new("world.level.spawn_xyz")?,
                    value: LogicalValue::Vec3([sx as f64, sy as f64, sz as f64]),
                    timestamp_ns,
                    plane: AttachmentPlane::Process,
                    source: "minecraft.save.world-facts".into(),
                    epoch_generation,
                });
            }
        }
        out.push(Observation {
            key: LogicalKey::new("world.advancements.completed_count")?,
            value: LogicalValue::Int(self.advancements.len() as i64),
            timestamp_ns,
            plane: AttachmentPlane::Process,
            source: "minecraft.save.world-facts".into(),
            epoch_generation,
        });
        Ok(out)
    }
}

/// Borrowed inputs for [`DecodeMinecraftWorldFacts`].
#[derive(Default)]
pub struct MinecraftWorldFactsRequest<'a> {
    /// Optional raw `level.dat` bytes (Java gzip, Java uncompressed BE, or Bedrock LE).
    pub level_dat_bytes: Option<&'a [u8]>,
    /// Optional `options.txt` contents.
    pub options_text: Option<&'a str>,
    /// Optional `stats/<uuid>.json` contents.
    pub stats_json: Option<&'a str>,
    /// Optional `advancements/<uuid>.json` contents.
    pub advancements_json: Option<&'a str>,
}

/// Typed `MasterRegistry` capability contract for `"minecraft.save.world-facts"`.
pub struct DecodeMinecraftWorldFacts;

impl Capability for DecodeMinecraftWorldFacts {
    const ID: &'static str = "minecraft.save.world-facts";
    type Request<'a> = MinecraftWorldFactsRequest<'a>;
    type Response = Result<MinecraftWorldFactsReport, String>;
}

/// Stateless provider implementing [`DecodeMinecraftWorldFacts`].
pub struct MinecraftSaveDecoder;

impl CapabilityProvider<DecodeMinecraftWorldFacts> for MinecraftSaveDecoder {
    const REGISTRY: &'static ModuleRegistry = &REGISTRY;

    fn invoke(
        &self,
        req: MinecraftWorldFactsRequest<'_>,
    ) -> Result<MinecraftWorldFactsReport, String> {
        let level = match req.level_dat_bytes {
            Some(bytes) => Some(decode_any_level_dat(bytes)?),
            None => None,
        };
        let key_bindings = match req.options_text {
            Some(txt) => parse_options(txt),
            None => BTreeMap::new(),
        };
        let stats = match req.stats_json {
            Some(raw) => Some(parse_stats(raw)?),
            None => None,
        };
        let advancements = match req.advancements_json {
            Some(raw) => parse_advancements(raw)?,
            None => Vec::new(),
        };
        Ok(MinecraftWorldFactsReport {
            level,
            key_bindings,
            stats,
            advancements,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use maelstrom_core::data_service::MasterRegistry;

    /// Wraps uncompressed `plain` in a valid RFC 1952 gzip container using a stored DEFLATE block.
    fn wrap_gzip_stored(plain: &[u8]) -> Vec<u8> {
        assert!(plain.len() <= u16::MAX as usize);
        let mut out = vec![0x1F, 0x8B, 8, 0, 0, 0, 0, 0, 0, 0xFF];
        out.push(0x01); // BFINAL=1, BTYPE=00 (stored)
        let len = plain.len() as u16;
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&(!len).to_le_bytes());
        out.extend_from_slice(plain);
        out.extend_from_slice(&crc32_ieee(plain).to_le_bytes());
        out.extend_from_slice(&(plain.len() as u32).to_le_bytes());
        out
    }

    fn build_bedrock_level_dat(name: &str, seed: i64, spawn: (i32, i32, i32)) -> Vec<u8> {
        let mut body = Vec::new();
        body.push(TAG_COMPOUND);
        body.extend_from_slice(&0u16.to_le_bytes()); // root name ""
                                                     // LevelName
        body.push(TAG_STRING);
        body.extend_from_slice(&(b"LevelName".len() as u16).to_le_bytes());
        body.extend_from_slice(b"LevelName");
        body.extend_from_slice(&(name.len() as u16).to_le_bytes());
        body.extend_from_slice(name.as_bytes());
        // RandomSeed
        body.push(TAG_LONG);
        body.extend_from_slice(&(b"RandomSeed".len() as u16).to_le_bytes());
        body.extend_from_slice(b"RandomSeed");
        body.extend_from_slice(&seed.to_le_bytes());
        // SpawnX, SpawnY, SpawnZ
        for (k, v) in [
            ("SpawnX", spawn.0),
            ("SpawnY", spawn.1),
            ("SpawnZ", spawn.2),
        ] {
            body.push(TAG_INT);
            body.extend_from_slice(&(k.len() as u16).to_le_bytes());
            body.extend_from_slice(k.as_bytes());
            body.extend_from_slice(&v.to_le_bytes());
        }
        // InventoryVersion
        body.push(TAG_STRING);
        body.extend_from_slice(&(b"InventoryVersion".len() as u16).to_le_bytes());
        body.extend_from_slice(b"InventoryVersion");
        body.extend_from_slice(&(b"1.26.65".len() as u16).to_le_bytes());
        body.extend_from_slice(b"1.26.65");
        body.push(TAG_END);

        let mut file = Vec::new();
        file.extend_from_slice(&10u32.to_le_bytes()); // storage_version = 10
        file.extend_from_slice(&(body.len() as u32).to_le_bytes());
        file.extend_from_slice(&body);
        file
    }

    fn build_java_nbt(name: &str, seed: i64) -> Vec<u8> {
        let mut nbt = Vec::new();
        nbt.push(TAG_COMPOUND);
        nbt.extend_from_slice(&0u16.to_be_bytes());
        nbt.push(TAG_COMPOUND);
        nbt.extend_from_slice(&(b"Data".len() as u16).to_be_bytes());
        nbt.extend_from_slice(b"Data");
        nbt.push(TAG_STRING);
        nbt.extend_from_slice(&(b"LevelName".len() as u16).to_be_bytes());
        nbt.extend_from_slice(b"LevelName");
        nbt.extend_from_slice(&(name.len() as u16).to_be_bytes());
        nbt.extend_from_slice(name.as_bytes());
        nbt.push(TAG_LONG);
        nbt.extend_from_slice(&(b"RandomSeed".len() as u16).to_be_bytes());
        nbt.extend_from_slice(b"RandomSeed");
        nbt.extend_from_slice(&seed.to_be_bytes());
        nbt.push(TAG_END);
        nbt.push(TAG_END);
        nbt
    }

    #[test]
    fn decodes_bedrock_le_and_java_gzip_level_dat_stats_advancements_and_projects_observations() {
        let mut reg = MasterRegistry::default();
        reg.register(&[
            &REGISTRY,
            &crate::keybind_import::REGISTRY,
            &maelstrom_core::logical_contract::REGISTRY,
        ])
        .unwrap();

        // 1. Bedrock Little-Endian `level.dat`
        let bedrock_bytes = build_bedrock_level_dat("CreativeVillage", 424242, (63, 70, -41));
        let rep = reg
            .call::<DecodeMinecraftWorldFacts, _>(
                &MinecraftSaveDecoder,
                MinecraftWorldFactsRequest {
                    level_dat_bytes: Some(&bedrock_bytes),
                    options_text: Some("key_key.forward:key.keyboard.w\n"),
                    stats_json: Some(r#"{"DataVersion":3953,"stats":{"minecraft:custom":{"minecraft:walk_one_cm":900}}}"#),
                    advancements_json: Some(r#"{"DataVersion":3953,"minecraft:story/root":{"criteria":{"crafting_table":"2026-12-06"},"done":true},"minecraft:story/mine_stone":{"done":false}}"#),
                },
            )
            .unwrap()
            .expect("decode bedrock");

        let lvl = rep.level.as_ref().unwrap();
        assert_eq!(lvl.level_name.as_deref(), Some("CreativeVillage"));
        assert_eq!(lvl.seed, Some(424242));
        assert_eq!(lvl.spawn, Some((63, 70, -41)));
        assert_eq!(lvl.version_name.as_deref(), Some("1.26.65"));
        assert_eq!(rep.key_bindings.get("MoveForward").copied(), Some(0x57));
        assert_eq!(rep.advancements.len(), 1);
        assert_eq!(rep.advancements[0].id, "minecraft:story/root");
        let obs = rep.to_logical_observations(1, 500).unwrap();
        assert_eq!(obs.len(), 4);

        // 2. Java Big-Endian gzip `level.dat` + CRC-32 tamper rejection
        let java_plain = build_java_nbt("SurvivalJava", -998877);
        let mut gz = wrap_gzip_stored(&java_plain);
        let java_lvl = decode_any_level_dat(&gz).expect("java gzip");
        assert_eq!(java_lvl.level_name.as_deref(), Some("SurvivalJava"));
        assert_eq!(java_lvl.seed, Some(-998877));

        // Corrupt CRC-32 byte fails closed!
        let crc_idx = gz.len() - 8;
        gz[crc_idx] ^= 0xFF;
        assert!(decode_gzip_nbt(&gz).is_err());
    }
}

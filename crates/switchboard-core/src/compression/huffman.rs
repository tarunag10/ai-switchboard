//! Canonical Huffman coding over an LZ token alphabet.
//!
//! The token alphabet is fixed and known to both encoder and decoder:
//!
//! * symbols `0..=255` are literals;
//! * symbols `256..=511` encode match lengths of `3..=258` (length - 3);
//! * symbol `512` is the end-of-stream marker.
//!
//! A match is serialized as its length symbol followed by a 16-bit
//! little-endian distance. Distances are stored raw rather than entropy coded:
//! the alphabet is uniform enough that this keeps the codec small while still
//! capturing the heavy skew in literal and match-length frequencies.
//!
//! The code table is transmitted as a compact list of `(symbol: u16 LE,
//! length: u8)` pairs, canonicalized, then bit-packed most-significant-bit
//! first. Decoding rebuilds the canonical table from those lengths and
//! rejects inconsistent tables, impossible codes, and out-of-window matches.

use super::lz::{Token, MAX_MATCH_LEN, MIN_MATCH_LEN};
use super::CompressionError;

/// Number of literal symbols.
pub const LITERAL_SYMBOLS: usize = 256;
/// Number of match-length symbols covering `3..=258` inclusive.
pub const LENGTH_SYMBOLS: usize = MAX_MATCH_LEN - MIN_MATCH_LEN + 1;
/// Total symbols excluding the end marker.
pub const SYMBOL_COUNT: usize = LITERAL_SYMBOLS + LENGTH_SYMBOLS;
/// End-of-stream marker symbol.
pub const EOS_SYMBOL: usize = SYMBOL_COUNT;
/// Full alphabet size including EOS.
pub const ALPHABET: usize = SYMBOL_COUNT + 1;

const MAX_CODE_LEN: u8 = 15;

/// Builds code lengths for the alphabet from symbol frequencies.
///
/// Uses a deterministic Huffman tree; if the tree depth would exceed
/// `MAX_CODE_LEN`, falls back to a balanced complete prefix code (possible
/// because `ALPHABET <= 2^15`). The result is always a valid prefix code.
fn build_lengths(freqs: &[u32; ALPHABET]) -> Option<[u8; ALPHABET]> {
    let mut active: Vec<(u32, usize)> = Vec::new();
    for (sym, &f) in freqs.iter().enumerate() {
        if f > 0 {
            active.push((f, sym));
        }
    }
    if active.is_empty() {
        return None;
    }

    let mut lengths = [0u8; ALPHABET];
    if active.len() == 1 {
        lengths[active[0].1] = 1;
        return Some(lengths);
    }

    // Deterministic leaf order: weight, then symbol index.
    active.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)));

    let mut children: Vec<(usize, usize)> = Vec::with_capacity(active.len());
    let mut heap: Vec<(u32, usize)> = Vec::with_capacity(active.len() * 2);
    for (leaf_idx, &(weight, _)) in active.iter().enumerate() {
        heap_push(&mut heap, (weight, leaf_idx));
    }

    let mut next_id = active.len();
    while heap.len() > 1 {
        let (w1, n1) = match heap_pop(&mut heap) {
            Some(v) => v,
            None => break,
        };
        let (w2, n2) = match heap_pop(&mut heap) {
            Some(v) => v,
            None => break,
        };
        let id = next_id;
        next_id += 1;
        children.push((n1, n2));
        heap_push(&mut heap, (w1.saturating_add(w2), id));
    }

    let root = match heap_pop(&mut heap) {
        Some((_, node)) => node,
        None => return None,
    };

    let mut max_depth = 0usize;
    let mut stack: Vec<(usize, usize)> = vec![(root, 0)];
    while let Some((node, depth)) = stack.pop() {
        if node < active.len() {
            let sym = active[node].1;
            lengths[sym] = depth.max(1) as u8;
            if depth > max_depth {
                max_depth = depth;
            }
        } else if let Some(&(left, right)) = children.get(node - active.len()) {
            stack.push((left, depth.saturating_add(1)));
            stack.push((right, depth.saturating_add(1)));
        }
    }

    if max_depth > MAX_CODE_LEN as usize {
        return Some(balanced_lengths(freqs));
    }
    Some(lengths)
}

/// Balanced complete prefix code used only when a Huffman tree is too deep.
///
/// Assigns length `k - 1` to the `2^k - n` most frequent symbols and length
/// `k` to the remaining `2n - 2^k`, where `k = ceil(log2(n))`. This satisfies
/// the Kraft equality exactly and keeps every code at most 10 bits wide for
/// the fixed 513-symbol alphabet.
fn balanced_lengths(freqs: &[u32; ALPHABET]) -> [u8; ALPHABET] {
    let mut lengths = [0u8; ALPHABET];
    let mut order: Vec<usize> = (0..ALPHABET).filter(|&s| freqs[s] > 0).collect();
    // Most frequent first; ties resolved by symbol index for determinism.
    order.sort_by(|&a, &b| freqs[b].cmp(&freqs[a]).then(a.cmp(&b)));
    let n = order.len();
    if n == 0 {
        return lengths;
    }
    if n == 1 {
        lengths[order[0]] = 1;
        return lengths;
    }
    let mut k = 1usize;
    while (1usize << k) < n {
        k += 1;
    }
    let total = 1usize << k;
    let short_count = total - n;
    for (idx, &sym) in order.iter().enumerate() {
        lengths[sym] = if idx < short_count {
            (k - 1).max(1) as u8
        } else {
            k as u8
        };
    }
    lengths
}

fn heap_push(heap: &mut Vec<(u32, usize)>, item: (u32, usize)) {
    heap.push(item);
    let mut idx = heap.len() - 1;
    while idx > 0 {
        let parent = (idx - 1) / 2;
        if heap[parent] <= heap[idx] {
            break;
        }
        heap.swap(parent, idx);
        idx = parent;
    }
}

fn heap_pop(heap: &mut Vec<(u32, usize)>) -> Option<(u32, usize)> {
    let last = heap.len().checked_sub(1)?;
    heap.swap(0, last);
    let out = heap.pop();
    if !heap.is_empty() {
        let mut idx = 0usize;
        loop {
            let left = idx * 2 + 1;
            let right = left + 1;
            let mut smallest = idx;
            if left < heap.len() && heap[left] < heap[smallest] {
                smallest = left;
            }
            if right < heap.len() && heap[right] < heap[smallest] {
                smallest = right;
            }
            if smallest == idx {
                break;
            }
            heap.swap(idx, smallest);
            idx = smallest;
        }
    }
    out
}

/// Canonical code assignment: returns `(code, length)` per symbol. Shorter
/// codes receive smaller numeric values at the same length; ties are broken
/// by ascending symbol index.
fn canonical_codes(lengths: &[u8; ALPHABET]) -> Vec<(u32, u8)> {
    let mut max_len = 0u8;
    for &l in lengths.iter() {
        if l > max_len {
            max_len = l;
        }
    }
    let mut bl_count = vec![0u32; max_len as usize + 1];
    for &l in lengths.iter() {
        if l > 0 {
            bl_count[l as usize] = bl_count[l as usize].saturating_add(1);
        }
    }
    let mut next_code = vec![0u32; max_len as usize + 2];
    let mut code = 0u32;
    for bits in 1..=max_len as usize {
        code = code.wrapping_add(bl_count[bits - 1]).wrapping_shl(1);
        next_code[bits] = code;
    }
    let mut out = vec![(0u32, 0u8); ALPHABET];
    for sym in 0..ALPHABET {
        let l = lengths[sym];
        if l > 0 {
            let c = next_code[l as usize];
            next_code[l as usize] = c.wrapping_add(1);
            out[sym] = (c, l);
        }
    }
    out
}

/// Most-significant-bit-first bit writer.
struct BitWriter {
    out: Vec<u8>,
    current: u8,
    nbits: u8,
}

impl BitWriter {
    fn new() -> Self {
        Self {
            out: Vec::new(),
            current: 0,
            nbits: 0,
        }
    }

    fn write_bits(&mut self, mut value: u32, mut count: u8) {
        while count > 0 {
            let take = count.min(8 - self.nbits);
            let shift = count - take;
            let mask = (1u32 << take) - 1;
            let chunk = (value >> shift) & mask;
            self.current = (((self.current as u16) << take) | (chunk as u16)) as u8;
            self.nbits += take;
            if self.nbits == 8 {
                self.out.push(self.current);
                self.current = 0;
                self.nbits = 0;
            }
            value = if shift >= 32 {
                0
            } else {
                value & ((1u32 << shift).wrapping_sub(1))
            };
            count -= take;
        }
    }

    fn finish(mut self) -> Vec<u8> {
        if self.nbits > 0 {
            self.current <<= 8 - self.nbits;
            self.out.push(self.current);
        }
        self.out
    }
}

/// Most-significant-bit-first bit reader.
struct BitReader<'a> {
    data: &'a [u8],
    bit_pos: usize,
}

impl<'a> BitReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, bit_pos: 0 }
    }

    fn read_bit(&mut self) -> Result<u32, CompressionError> {
        let total = self.data.len().saturating_mul(8);
        if self.bit_pos >= total {
            return Err(CompressionError::UnexpectedEof);
        }
        let byte_idx = self.bit_pos / 8;
        let bit_idx = 7 - (self.bit_pos % 8);
        let byte = match self.data.get(byte_idx) {
            Some(b) => *b,
            None => return Err(CompressionError::UnexpectedEof),
        };
        self.bit_pos += 1;
        Ok(((byte >> bit_idx) & 1) as u32)
    }

    fn read_bits(&mut self, count: u8) -> Result<u32, CompressionError> {
        let mut acc = 0u32;
        for _ in 0..count {
            acc = (acc << 1) | self.read_bit()?;
        }
        Ok(acc)
    }
}

fn length_symbol(len: u16) -> usize {
    let clamped = (len as usize).clamp(MIN_MATCH_LEN, MAX_MATCH_LEN);
    LITERAL_SYMBOLS + (clamped - MIN_MATCH_LEN)
}

fn symbol_length(sym: usize) -> Option<u16> {
    if sym >= LITERAL_SYMBOLS && sym < SYMBOL_COUNT {
        Some((sym - LITERAL_SYMBOLS + MIN_MATCH_LEN) as u16)
    } else {
        None
    }
}

/// Encodes a token stream into the compressed payload (no stream header).
pub fn encode_tokens(tokens: &[Token]) -> Vec<u8> {
    let mut freqs = [0u32; ALPHABET];
    for token in tokens {
        match *token {
            Token::Literal(b) => {
                let slot = &mut freqs[b as usize];
                *slot = slot.saturating_add(1);
            }
            Token::Match { len, .. } => {
                let sym = length_symbol(len);
                let slot = &mut freqs[sym];
                *slot = slot.saturating_add(1);
            }
        }
    }
    freqs[EOS_SYMBOL] = freqs[EOS_SYMBOL].saturating_add(1);

    let mut lengths = match build_lengths(&freqs) {
        Some(l) => l,
        None => balanced_lengths(&freqs),
    };
    // Defensive: guarantee the EOS code exists even on degenerate paths.
    if lengths[EOS_SYMBOL] == 0 {
        lengths = balanced_lengths(&freqs);
        if lengths[EOS_SYMBOL] == 0 {
            lengths[EOS_SYMBOL] = 1;
        }
    }
    let codes = canonical_codes(&lengths);

    let mut table: Vec<(u16, u8)> = Vec::new();
    for sym in 0..ALPHABET {
        if lengths[sym] > 0 {
            table.push((sym as u16, lengths[sym]));
        }
    }

    let mut out = Vec::new();
    let table_len = table.len() as u16;
    out.extend_from_slice(&table_len.to_le_bytes());
    for &(sym, l) in &table {
        out.extend_from_slice(&sym.to_le_bytes());
        out.push(l);
    }

    let mut bw = BitWriter::new();
    for token in tokens {
        match *token {
            Token::Literal(b) => {
                let (code, l) = codes[b as usize];
                bw.write_bits(code, l);
            }
            Token::Match { distance, len } => {
                let sym = length_symbol(len);
                let (code, l) = codes[sym];
                bw.write_bits(code, l);
                bw.write_bits(distance as u32, 16);
            }
        }
    }
    let (eos_code, eos_len) = codes[EOS_SYMBOL];
    bw.write_bits(eos_code, eos_len);

    out.extend_from_slice(&bw.finish());
    out
}

/// Decodes a compressed payload (no header) into exactly `expected_len` bytes.
///
/// Rejects truncated input, invalid code tables, out-of-window distances,
/// overlong matches, and trailing non-padding symbols. Never panics.
pub fn decode_payload(payload: &[u8], expected_len: usize) -> Result<Vec<u8>, CompressionError> {
    if payload.len() < 2 {
        return Err(CompressionError::UnexpectedEof);
    }
    let table_len = u16::from_le_bytes([payload[0], payload[1]]) as usize;
    let table_bytes = table_len
        .checked_mul(3)
        .ok_or(CompressionError::Malformed)?;
    let header_end = 2usize
        .checked_add(table_bytes)
        .ok_or(CompressionError::Malformed)?;
    if header_end > payload.len() {
        return Err(CompressionError::UnexpectedEof);
    }

    let mut lengths = [0u8; ALPHABET];
    let mut offset = 2usize;
    for _ in 0..table_len {
        let sym = u16::from_le_bytes([payload[offset], payload[offset + 1]]) as usize;
        let l = payload[offset + 2];
        offset += 3;
        if sym >= ALPHABET || l == 0 || l > MAX_CODE_LEN {
            return Err(CompressionError::InvalidCodeTable);
        }
        if lengths[sym] != 0 {
            return Err(CompressionError::InvalidCodeTable);
        }
        lengths[sym] = l;
    }
    if lengths[EOS_SYMBOL] == 0 {
        return Err(CompressionError::InvalidCodeTable);
    }

    let mut decode: Vec<Vec<(u32, u16)>> = vec![Vec::new(); MAX_CODE_LEN as usize + 1];
    {
        let codes = canonical_codes(&lengths);
        for (sym, &(code, l)) in codes.iter().enumerate() {
            if l > 0 {
                decode[l as usize].push((code, sym as u16));
            }
        }
        for bucket in decode.iter_mut() {
            bucket.sort_by(|a, b| a.0.cmp(&b.0));
        }
    }

    let mut reader = BitReader::new(&payload[header_end..]);
    let mut out: Vec<u8> = Vec::with_capacity(expected_len.min(1 << 20));
    let mut guard = 0usize;
    let guard_limit = expected_len.saturating_add(2);

    loop {
        guard = guard.saturating_add(1);
        if guard > guard_limit.saturating_add(1) {
            return Err(CompressionError::Malformed);
        }
        let sym = decode_symbol(&mut reader, &decode)?;
        if sym == EOS_SYMBOL {
            break;
        }
        if sym < LITERAL_SYMBOLS {
            if out.len() >= expected_len {
                return Err(CompressionError::LengthMismatch);
            }
            out.push(sym as u8);
        } else {
            let len = match symbol_length(sym) {
                Some(l) => l as usize,
                None => return Err(CompressionError::InvalidMatchLength),
            };
            let distance = reader.read_bits(16)? as usize;
            if distance == 0 || distance > out.len() {
                return Err(CompressionError::InvalidDistance);
            }
            if out
                .len()
                .checked_add(len)
                .map_or(true, |v| v > expected_len)
            {
                return Err(CompressionError::InvalidMatchLength);
            }
            for _ in 0..len {
                let src = out.len() - distance;
                let b = out[src];
                out.push(b);
            }
        }
    }

    if out.len() != expected_len {
        return Err(CompressionError::LengthMismatch);
    }
    Ok(out)
}

fn decode_symbol(
    reader: &mut BitReader<'_>,
    decode: &[Vec<(u32, u16)>],
) -> Result<usize, CompressionError> {
    let mut code = 0u32;
    for len in 1..=MAX_CODE_LEN as usize {
        let bit = reader.read_bit()?;
        code = (code << 1) | bit;
        if let Some(bucket) = decode.get(len) {
            if let Ok(idx) = bucket.binary_search_by(|probe| probe.0.cmp(&code)) {
                return Ok(bucket[idx].1 as usize);
            }
        }
    }
    Err(CompressionError::Malformed)
}

//! LZ77-style greedy matcher over a 32 KiB sliding window.
//!
//! Produces a token stream of literals and (distance, length) matches. The
//! matcher is deterministic: the window is a fixed-size ring buffer with a
//! simple hash-chain index, and every tie is broken in favor of the longest
//! match (then the nearest). No randomness or concurrent state is involved.

/// Size of the backward-reference window in bytes.
pub const WINDOW_SIZE: usize = 32 * 1024;

/// Maximum length of a single LZ match, keeping tokens small.
pub const MAX_MATCH_LEN: usize = 258;

/// Minimum match length we bother encoding at all.
pub const MIN_MATCH_LEN: usize = 3;

const HASH_BITS: u32 = 15;
const HASH_SIZE: usize = 1 << HASH_BITS;
const HASH_MASK: usize = HASH_SIZE - 1;

const NO_POS: u32 = u32::MAX;

/// A single LZ token consumed by the Huffman stage.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Token {
    /// A raw byte.
    Literal(u8),
    /// A back-reference to `len` bytes located `distance` bytes earlier.
    Match { distance: u16, len: u16 },
}

/// Match-finding state: a ring buffer to verify matches and a hash-chain
/// index to find candidates.
pub struct Window {
    max_chain: usize,
    head: Vec<u32>,
    prev: Vec<u32>,
}

impl Window {
    /// Creates a fresh window with the given maximum chain search depth.
    pub fn new(max_chain: usize) -> Self {
        Self {
            max_chain: max_chain.clamp(1, 1024),
            head: vec![NO_POS; HASH_SIZE],
            prev: Vec::new(),
        }
    }

    fn hash_at(input: &[u8], pos: usize) -> usize {
        // Guarded by callers; this is only invoked with pos + 2 < len.
        let a = input[pos] as usize;
        let b = input[pos + 1] as usize;
        let c = input[pos + 2] as usize;
        ((a << 10) ^ (b << 5) ^ c) & HASH_MASK
    }
}

/// Tokenizes `input` using greedy longest-match search.
///
/// The returned tokens reproduce `input` exactly when replayed in order.
pub fn tokenize(input: &[u8], window: &mut Window, min_match_len: usize) -> Vec<Token> {
    let len = input.len();
    let min_match_len = min_match_len.clamp(MIN_MATCH_LEN, MAX_MATCH_LEN);
    // Position-indexed previous-link table sized to the input, so we can walk
    // chains without wrapping arithmetic. This is O(n) memory, matching the
    // input size, which keeps the code simple and overflow-free.
    window.prev.clear();
    window.prev.resize(len, NO_POS);
    window.head.clear();
    window.head.resize(HASH_SIZE, NO_POS);

    let mut tokens = Vec::new();
    let mut pos = 0usize;

    while pos < len {
        let mut best_len = 0usize;
        let mut best_distance = 0usize;

        if pos + MIN_MATCH_LEN <= len {
            let h = Window::hash_at(input, pos);
            let mut candidate = window.head[h];
            let mut chain = 0usize;

            while candidate != NO_POS && chain < window.max_chain {
                let cpos = candidate as usize;
                if cpos >= pos {
                    break;
                }
                let distance = pos - cpos;
                if distance <= WINDOW_SIZE {
                    let max_len = (len - pos).min(MAX_MATCH_LEN);
                    let mut mlen = 0usize;
                    while mlen < max_len && input[cpos + mlen] == input[pos + mlen] {
                        mlen += 1;
                    }
                    if mlen >= min_match_len
                        && (mlen > best_len || (mlen == best_len && distance < best_distance))
                    {
                        best_len = mlen;
                        best_distance = distance;
                        if mlen >= MAX_MATCH_LEN {
                            break;
                        }
                    }
                }
                let next = window.prev[cpos];
                if next == candidate {
                    break;
                }
                candidate = next;
                chain += 1;
            }
        }

        if best_len >= min_match_len {
            tokens.push(Token::Match {
                distance: best_distance as u16,
                len: best_len as u16,
            });
            insert_range(input, window, pos, best_len);
            pos += best_len;
        } else {
            tokens.push(Token::Literal(input[pos]));
            insert_range(input, window, pos, 1);
            pos += 1;
        }
    }

    tokens
}

fn insert_range(input: &[u8], window: &mut Window, pos: usize, count: usize) {
    let len = input.len();
    for offset in 0..count {
        let p = pos + offset;
        if p + MIN_MATCH_LEN > len {
            break;
        }
        let h = Window::hash_at(input, p);
        window.prev[p] = window.head[h];
        window.head[h] = p as u32;
    }
}

/// Replays a token stream into an output buffer, validating distances.
///
/// Returns `None` if a match references data before the start of the output
/// or runs beyond `expected_len`, keeping decompression panic-free.
#[allow(dead_code)]
pub fn replay(tokens: &[Token], expected_len: usize) -> Option<Vec<u8>> {
    let mut out: Vec<u8> = Vec::with_capacity(expected_len.min(1 << 20));
    for token in tokens {
        match *token {
            Token::Literal(b) => {
                if out.len() >= expected_len {
                    return None;
                }
                out.push(b);
            }
            Token::Match { distance, len } => {
                let d = distance as usize;
                let l = len as usize;
                if d == 0 || d > out.len() {
                    return None;
                }
                if out.len().checked_add(l)? > expected_len {
                    return None;
                }
                for _ in 0..l {
                    let src = out.len() - d;
                    let b = out[src];
                    out.push(b);
                }
            }
        }
    }
    if out.len() == expected_len {
        Some(out)
    } else {
        None
    }
}

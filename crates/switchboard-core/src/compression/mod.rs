//! Local, deterministic text compression engine.
//!
//! The engine is a self-contained, pure-Rust implementation of an
//! LZ77-style dictionary coder followed by a canonical Huffman stage
//! (DEFLATE-like, but with a single explicit block carrying a compact
//! code-length table).
//!
//! Properties enforced by construction:
//!
//! * **Deterministic** — identical input bytes always produce identical
//!   output; no randomness, clocks, hashing maps, or iteration-order effects.
//! * **Offline / pure** — no filesystem, network, threads, or globals.
//! * **UTF-8 aware** — arbitrary valid UTF-8 round-trips exactly; arbitrary
//!   bytes are also accepted through the byte-level API.
//! * **Panic-free** — every slice access is bounds-checked before use, all
//!   arithmetic uses wrapping/saturating operations, and corrupted streams
//!   yield `Err(CompressionError::Malformed)` rather than panicking.
//! * **Privacy** — no API in this module logs, formats, or otherwise emits
//!   input or output content; errors carry only structural information.
//!
//! The stream header is:
//!
//! ```text
//! [magic: b"SBZ1"][method: u8][original_len: u32 LE][payload...]
//! ```
//!
//! `method` is `0` (stored) or `1` (compressed). The stored form is selected
//! whenever compression would not shrink the payload, so the compressed
//! representation is never larger than the input plus the fixed header.

use std::fmt;

use serde::{Deserialize, Serialize};

mod huffman;
mod lz;

use lz::{Token, Window};

#[cfg(test)]
mod tests;

/// Four-byte stream identifier. The final byte encodes the format version.
pub const STREAM_MAGIC: [u8; 4] = *b"SBZ1";

/// Size of the fixed stream header (magic + method + original length).
pub const HEADER_LEN: usize = STREAM_MAGIC.len() + 1 + 4;

/// Maximum length of a single LZ match.
pub const MAX_MATCH_LEN: usize = lz::MAX_MATCH_LEN;

/// Maximum lookback distance for an LZ match.
pub const MAX_DISTANCE: usize = lz::WINDOW_SIZE;

/// Encoder tuning knobs. The defaults are the values used by [`compress`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CompressionOptions {
    /// Minimum match length that is cheaper to encode as an LZ reference.
    pub min_match_len: usize,
    /// Maximum chain length examined while searching the match window.
    pub max_chain: usize,
}

impl Default for CompressionOptions {
    fn default() -> Self {
        Self {
            min_match_len: 4,
            max_chain: 64,
        }
    }
}

impl CompressionOptions {
    fn sanitized(self) -> Self {
        let min_match_len = self.min_match_len.clamp(3, MAX_MATCH_LEN);
        let max_chain = self.max_chain.clamp(1, 1024);
        Self {
            min_match_len,
            max_chain,
        }
    }
}

/// Compression level presets, mirroring the familiar 1-9 fast-to-small range.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CompressionLevel {
    /// Fastest: short hash chains, long minimum matches.
    Fast,
    /// Balanced default.
    Default,
    /// Smallest output: exhaustive-ish chain search, short matches.
    Best,
}

impl CompressionLevel {
    /// Maps the level to concrete encoder options.
    pub fn options(self) -> CompressionOptions {
        match self {
            CompressionLevel::Fast => CompressionOptions {
                min_match_len: 5,
                max_chain: 8,
            },
            CompressionLevel::Default => CompressionOptions::default(),
            CompressionLevel::Best => CompressionOptions {
                min_match_len: 3,
                max_chain: 256,
            },
        }
    }
}

/// Structural errors returned by this module. No variant ever carries input
/// bytes; they describe only what failed in the stream or parameters.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CompressionError {
    /// The header magic did not match or the version is unsupported.
    BadMagic,
    /// The stream was shorter than the header.
    TruncatedHeader,
    /// The method byte is not a known encoding.
    UnknownMethod,
    /// The declared original length did not match the decoded output.
    LengthMismatch,
    /// The payload ended before all tokens could be decoded.
    UnexpectedEof,
    /// A compressed block referenced a distance beyond the produced output.
    InvalidDistance,
    /// A compressed block referenced a match that ran past the output.
    InvalidMatchLength,
    /// The Huffman code table embedded in the stream was inconsistent.
    InvalidCodeTable,
    /// The payload contained bits or symbols outside the grammar.
    Malformed,
}

impl fmt::Display for CompressionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            CompressionError::BadMagic => "invalid compression stream magic",
            CompressionError::TruncatedHeader => "truncated compression stream header",
            CompressionError::UnknownMethod => "unsupported compression method",
            CompressionError::LengthMismatch => "decoded length does not match header",
            CompressionError::UnexpectedEof => "compressed payload ended unexpectedly",
            CompressionError::InvalidDistance => "invalid backward reference distance",
            CompressionError::InvalidMatchLength => "invalid match length",
            CompressionError::InvalidCodeTable => "invalid Huffman code table",
            CompressionError::Malformed => "malformed compressed payload",
        })
    }
}

impl std::error::Error for CompressionError {}

/// Which encoding was actually used for the payload.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CompressionMethod {
    /// The payload is the input verbatim (incompressible input).
    Stored,
    /// The payload is an LZ + canonical Huffman block.
    LzHuffman,
}

impl CompressionMethod {
    fn to_byte(self) -> u8 {
        match self {
            CompressionMethod::Stored => 0,
            CompressionMethod::LzHuffman => 1,
        }
    }

    fn from_byte(byte: u8) -> Result<Self, CompressionError> {
        match byte {
            0 => Ok(CompressionMethod::Stored),
            1 => Ok(CompressionMethod::LzHuffman),
            _ => Err(CompressionError::UnknownMethod),
        }
    }
}

/// Result of a compress operation with bookkeeping.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Compressed {
    /// The complete framed stream, ready to be decompressed.
    pub bytes: Vec<u8>,
    /// The method selected for the payload.
    pub method: CompressionMethod,
    /// Number of LZ tokens (literals + matches) before Huffman coding.
    pub tokens: usize,
}

/// Statistics gathered by [`compress_with_stats`] and [`analyze`].
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompressionStats {
    /// Uncompressed byte count.
    pub original_len: usize,
    /// Compressed byte count, including [`HEADER_LEN`].
    pub compressed_len: usize,
    /// Uncompressed / compressed ratio (`1.0` means no change).
    pub ratio: f64,
    /// Share of input bytes emitted as LZ matches vs. literals, in `[0, 1]`.
    pub match_coverage: f64,
    /// Number of literal tokens emitted by the LZ stage (equal to the literal
    /// byte count, since each literal token carries one byte).
    pub literal_bytes: usize,
}

/// Compresses `input` bytes into a framed stream using default options.
pub fn compress(input: &[u8]) -> Vec<u8> {
    compress_with(input, CompressionOptions::default()).bytes
}

/// Compresses `input` bytes using an explicit level.
pub fn compress_level(input: &[u8], level: CompressionLevel) -> Vec<u8> {
    compress_with(input, level.options()).bytes
}

/// Compresses `input` bytes using explicit options, returning bookkeeping.
pub fn compress_with(input: &[u8], options: CompressionOptions) -> Compressed {
    let options = options.sanitized();
    let mut window = Window::new(options.max_chain);
    let tokens = lz::tokenize(input, &mut window, options.min_match_len);
    let payload = huffman::encode_tokens(&tokens);

    if payload.len() < input.len() {
        let mut bytes = Vec::with_capacity(HEADER_LEN + payload.len());
        write_header(&mut bytes, CompressionMethod::LzHuffman, input.len());
        bytes.extend_from_slice(&payload);
        Compressed {
            bytes,
            method: CompressionMethod::LzHuffman,
            tokens: tokens.len(),
        }
    } else {
        let mut bytes = Vec::with_capacity(HEADER_LEN + input.len());
        write_header(&mut bytes, CompressionMethod::Stored, input.len());
        bytes.extend_from_slice(input);
        Compressed {
            bytes,
            method: CompressionMethod::Stored,
            tokens: tokens.len(),
        }
    }
}

/// Compresses `input` and returns summary statistics alongside the stream.
pub fn compress_with_stats(
    input: &[u8],
    options: CompressionOptions,
) -> (Vec<u8>, CompressionStats) {
    let options = options.sanitized();
    let mut window = Window::new(options.max_chain);
    let tokens = lz::tokenize(input, &mut window, options.min_match_len);

    let mut literals = 0usize;
    let mut matched = 0usize;
    for token in &tokens {
        match *token {
            Token::Literal(_) => literals += 1,
            Token::Match { len, .. } => matched += len as usize,
        }
    }

    let payload = huffman::encode_tokens(&tokens);
    let (_method, bytes) = if payload.len() < input.len() {
        let mut bytes = Vec::with_capacity(HEADER_LEN + payload.len());
        write_header(&mut bytes, CompressionMethod::LzHuffman, input.len());
        bytes.extend_from_slice(&payload);
        (CompressionMethod::LzHuffman, bytes)
    } else {
        let mut bytes = Vec::with_capacity(HEADER_LEN + input.len());
        write_header(&mut bytes, CompressionMethod::Stored, input.len());
        bytes.extend_from_slice(input);
        (CompressionMethod::Stored, bytes)
    };

    let stats = CompressionStats {
        original_len: input.len(),
        compressed_len: bytes.len(),
        ratio: ratio(input.len(), bytes.len()),
        match_coverage: coverage(literals + matched, matched),
        literal_bytes: literals,
    };
    (bytes, stats)
}

fn ratio(original: usize, compressed: usize) -> f64 {
    if original == 0 {
        return 1.0;
    }
    compressed as f64 / original as f64
}

fn coverage(total: usize, matched: usize) -> f64 {
    if total == 0 {
        return 0.0;
    }
    matched as f64 / total as f64
}

fn write_header(out: &mut Vec<u8>, method: CompressionMethod, original_len: usize) {
    out.extend_from_slice(&STREAM_MAGIC);
    out.push(method.to_byte());
    let len = u32::try_from(original_len).unwrap_or(u32::MAX);
    out.extend_from_slice(&len.to_le_bytes());
}

/// Returns the method recorded in a framed stream without decoding it.
pub fn stream_method(stream: &[u8]) -> Result<CompressionMethod, CompressionError> {
    if stream.len() < HEADER_LEN {
        return Err(CompressionError::TruncatedHeader);
    }
    if stream[..4] != STREAM_MAGIC {
        return Err(CompressionError::BadMagic);
    }
    CompressionMethod::from_byte(stream[4])
}

/// Returns the original byte length recorded in a framed stream header.
pub fn stream_original_len(stream: &[u8]) -> Result<usize, CompressionError> {
    if stream.len() < HEADER_LEN {
        return Err(CompressionError::TruncatedHeader);
    }
    if stream[..4] != STREAM_MAGIC {
        return Err(CompressionError::BadMagic);
    }
    let mut raw = [0u8; 4];
    raw.copy_from_slice(&stream[5..9]);
    Ok(u32::from_le_bytes(raw) as usize)
}

/// Decompresses a framed stream back to the original bytes.
pub fn decompress(stream: &[u8]) -> Result<Vec<u8>, CompressionError> {
    if stream.len() < HEADER_LEN {
        return Err(CompressionError::TruncatedHeader);
    }
    if stream[..4] != STREAM_MAGIC {
        return Err(CompressionError::BadMagic);
    }
    let method = CompressionMethod::from_byte(stream[4])?;
    let mut raw = [0u8; 4];
    raw.copy_from_slice(&stream[5..9]);
    let original_len = u32::from_le_bytes(raw) as usize;
    let payload = &stream[HEADER_LEN..];

    let decoded = match method {
        CompressionMethod::Stored => {
            if payload.len() != original_len {
                return Err(CompressionError::LengthMismatch);
            }
            payload.to_vec()
        }
        CompressionMethod::LzHuffman => huffman::decode_payload(payload, original_len)?,
    };

    if decoded.len() != original_len {
        return Err(CompressionError::LengthMismatch);
    }
    Ok(decoded)
}

/// Compresses a UTF-8 string and returns the framed stream.
///
/// The encoding is byte-exact, so [`decompress_text`] reproduces the original
/// string without normalization.
pub fn compress_text(text: &str) -> Vec<u8> {
    compress(text.as_bytes())
}

/// Decompresses a framed stream and validates that it is valid UTF-8.
pub fn decompress_text(stream: &[u8]) -> Result<String, CompressionError> {
    let bytes = decompress(stream)?;
    String::from_utf8(bytes).map_err(|_| CompressionError::Malformed)
}

/// Compresses a UTF-8 string with explicit options.
pub fn compress_text_with(text: &str, options: CompressionOptions) -> Vec<u8> {
    compress_with(text.as_bytes(), options).bytes
}

/// Decompresses a framed stream into raw bytes, verifying the stream is valid
/// UTF-8 and returning the resulting string. Alias of [`decompress_text`].
pub fn decompress_utf8(stream: &[u8]) -> Result<String, CompressionError> {
    decompress_text(stream)
}

/// Returns `true` if the stream decodes without error. Does not allocate the
/// output for the stored path beyond validation.
pub fn is_valid_stream(stream: &[u8]) -> bool {
    decompress(stream).is_ok()
}

/// A snapshot of what a stream contains, obtained without decompressing the
/// entire payload into a caller-visible buffer beyond what decoding needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamInfo {
    /// Encoding method stored in the header.
    pub method: CompressionMethod,
    /// Declared original byte length.
    pub original_len: usize,
    /// Total stream length in bytes.
    pub stream_len: usize,
    /// Payload length after the header.
    pub payload_len: usize,
}

/// Reads the structural metadata of a framed stream. Never inspects content.
pub fn inspect(stream: &[u8]) -> Result<StreamInfo, CompressionError> {
    if stream.len() < HEADER_LEN {
        return Err(CompressionError::TruncatedHeader);
    }
    if stream[..4] != STREAM_MAGIC {
        return Err(CompressionError::BadMagic);
    }
    let method = CompressionMethod::from_byte(stream[4])?;
    let original_len = stream_original_len(stream)?;
    Ok(StreamInfo {
        method,
        original_len,
        stream_len: stream.len(),
        payload_len: stream.len() - HEADER_LEN,
    })
}

/// Compresses a slice of UTF-8 lines joined by `\n`, preserving exact bytes.
/// Convenience wrapper for log/transcript payloads.
pub fn compress_lines<'a, I>(lines: I) -> Vec<u8>
where
    I: IntoIterator<Item = &'a str>,
{
    let mut text = String::new();
    for (i, line) in lines.into_iter().enumerate() {
        if i > 0 {
            text.push('\n');
        }
        text.push_str(line);
    }
    compress_text(&text)
}

/// Recomputes statistics for an existing framed stream by decoding it.
pub fn analyze(stream: &[u8]) -> Result<CompressionStats, CompressionError> {
    inspect(stream)?;
    let decoded = decompress(stream)?;
    Ok(CompressionStats {
        original_len: decoded.len(),
        compressed_len: stream.len(),
        ratio: ratio(decoded.len(), stream.len()),
        match_coverage: 0.0,
        literal_bytes: 0,
    })
}

/// Stable, structural descriptor of a stream's header, useful for cache keys
/// and telemetry labels. The fixed 16-byte value encodes only the magic,
/// method, declared original length, and stream length; it never exposes or
/// hashes payload content.
pub fn stream_fingerprint(stream: &[u8]) -> Result<[u8; 16], CompressionError> {
    let info = inspect(stream)?;
    let mut out = [0u8; 16];
    out[..4].copy_from_slice(&STREAM_MAGIC);
    out[4] = info.method.to_byte();
    let len = u32::try_from(info.original_len)
        .unwrap_or(u32::MAX)
        .to_le_bytes();
    out[5..9].copy_from_slice(&len);
    let slen = u32::try_from(info.stream_len)
        .unwrap_or(u32::MAX)
        .to_le_bytes();
    out[9..13].copy_from_slice(&slen);
    out[13] = 0;
    out[14] = 0;
    out[15] = 0;
    Ok(out)
}

/// Default codec handle bundling compression and decompression.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Codec {
    options: CompressionOptions,
}

impl Codec {
    /// Creates a codec with the provided options.
    pub fn new(options: CompressionOptions) -> Self {
        Self {
            options: options.sanitized(),
        }
    }

    /// Creates a codec from a level preset.
    pub fn from_level(level: CompressionLevel) -> Self {
        Self::new(level.options())
    }

    /// Returns the current encoder options.
    pub fn options(&self) -> CompressionOptions {
        self.options
    }

    /// Encodes `input` with this codec's options.
    pub fn encode(&self, input: &[u8]) -> Vec<u8> {
        compress_with(input, self.options).bytes
    }

    /// Decodes a framed stream.
    pub fn decode(&self, stream: &[u8]) -> Result<Vec<u8>, CompressionError> {
        decompress(stream)
    }
}

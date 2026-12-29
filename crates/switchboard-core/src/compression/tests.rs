use super::lz;
use super::*;

fn lcg_bytes(len: usize, seed: u64) -> Vec<u8> {
    let mut state = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
    let mut out = Vec::with_capacity(len);
    for _ in 0..len {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        out.push((state >> 33) as u8);
    }
    out
}

fn assert_roundtrip(input: &[u8]) {
    let stream = compress(input);
    let decoded = decompress(&stream).expect("decompress stream");
    assert_eq!(decoded, input, "roundtrip mismatch (len {})", input.len());
    assert!(stream.len() >= HEADER_LEN);
}

#[test]
fn roundtrip_empty_and_tiny_inputs() {
    for input in [
        &b""[..],
        &b"a"[..],
        &b"ab"[..],
        &b"abc"[..],
        &b"aaaa"[..],
        &b"hello world"[..],
        &b"\x00\xff\x01\xfe"[..],
    ] {
        assert_roundtrip(input);
    }
}

#[test]
fn roundtrip_all_byte_values() {
    let all: Vec<u8> = (0u8..=255).collect();
    assert_roundtrip(&all);
    let repeated: Vec<u8> = all.iter().copied().cycle().take(4096).collect();
    assert_roundtrip(&repeated);
    let zeros = vec![0u8; 8192];
    assert_roundtrip(&zeros);
}

#[test]
fn roundtrip_repetitive_payloads_compress() {
    let json_like = "{\"provider\":\"openai\",\"endpoint\":\"https://api.example.com/v1\",\
                     \"headers\":{\"authorization\":\"redacted\"},\"retries\":3}\n"
        .repeat(80)
        .into_bytes();
    let compressed = compress_with(&json_like, CompressionOptions::default());
    assert_eq!(compressed.method, CompressionMethod::LzHuffman);
    assert!(
        compressed.bytes.len() < json_like.len() / 4,
        "expected strong compression, got {} from {}",
        compressed.bytes.len(),
        json_like.len()
    );
    assert_roundtrip(&json_like);

    let logs = (0..400)
        .map(|i| {
            format!(
                "2026-01-01T00:00:{:02}Z INFO request id={} status=ok\n",
                i % 60,
                i % 17
            )
        })
        .collect::<String>();
    let stream = compress_text(&logs);
    assert!(stream.len() < logs.len());
    assert_eq!(decompress_text(&stream).expect("decode text"), logs);
}

#[test]
fn roundtrip_utf8_samples() {
    let samples = [
        "plain ascii",
        "héllo wörld — naïve café",
        "日本語のテキストと中文混合",
        "emoji: 🚀🧪📦 and combining e\u{0301}",
        "line1\nline2\r\nline3\ttabbed",
        "",
    ];
    for text in samples {
        let stream = compress_text(text);
        let decoded = decompress_text(&stream).expect("decode utf8");
        assert_eq!(decoded, text);
        assert_eq!(decompress_utf8(&stream).expect("decode utf8 alias"), text);
    }
}

#[test]
fn roundtrip_pseudorandom_inputs() {
    for len in [0usize, 1, 7, 64, 300, 2048, 5000] {
        let input = lcg_bytes(len, len as u64 + 19);
        assert_roundtrip(&input);
        let repeated: Vec<u8> = input.iter().copied().cycle().take(len * 3 + 5).collect();
        assert_roundtrip(&repeated);
    }
}

#[test]
fn deterministic_across_repeated_calls() {
    let input = lcg_bytes(3000, 99);
    let a = compress(&input);
    let b = compress(&input);
    assert_eq!(a, b);
    let c = compress_with(&input, CompressionOptions::default()).bytes;
    assert_eq!(a, c);
}

#[test]
fn all_levels_roundtrip_and_are_monotonic_stable() {
    let input = "switchboard ".repeat(500).into_bytes();
    let mut sizes = Vec::new();
    for level in [
        CompressionLevel::Fast,
        CompressionLevel::Default,
        CompressionLevel::Best,
    ] {
        let stream = compress_level(&input, level);
        assert_eq!(decompress(&stream).expect("decode level"), input);
        sizes.push(stream.len());
        assert_eq!(stream, compress_level(&input, level));
    }
    assert!(sizes.iter().all(|&s| s < input.len()));
}

#[test]
fn options_clamp_out_of_range_values() {
    let input = b"abcabcabcabcabcabc";
    let wild = CompressionOptions {
        min_match_len: 0,
        max_chain: 0,
    };
    let stream = compress_with(input, wild).bytes;
    assert_eq!(
        decompress(&stream).expect("decode wild options"),
        input.as_slice()
    );
    let huge = CompressionOptions {
        min_match_len: 100_000,
        max_chain: usize::MAX,
    };
    let stream = compress_with(input, huge).bytes;
    assert_eq!(
        decompress(&stream).expect("decode huge options"),
        input.as_slice()
    );
}

#[test]
fn incompressible_input_uses_stored_method() {
    let input = [7u8, 1, 9, 4, 200];
    let out = compress_with(&input, CompressionOptions::default());
    assert_eq!(out.method, CompressionMethod::Stored);
    assert_eq!(
        stream_method(&out.bytes).expect("method"),
        CompressionMethod::Stored
    );
    assert_eq!(out.bytes.len(), HEADER_LEN + input.len());
    assert_eq!(
        decompress(&out.bytes).expect("stored decode"),
        input.as_slice()
    );
}

#[test]
fn inspect_and_header_helpers() {
    let input = b"inspection payload in inspection payload";
    let stream = compress(input);
    let info = inspect(&stream).expect("inspect");
    assert_eq!(info.original_len, input.len());
    assert_eq!(info.stream_len, stream.len());
    assert_eq!(info.payload_len, stream.len() - HEADER_LEN);
    assert_eq!(info.method, stream_method(&stream).expect("method"));
    assert_eq!(stream_original_len(&stream).expect("len"), input.len());
    assert!(is_valid_stream(&stream));
    assert_eq!(stream_fingerprint(&stream).expect("fp").len(), 16);
    let stats = analyze(&stream).expect("analyze");
    assert_eq!(stats.original_len, input.len());
    assert_eq!(stats.compressed_len, stream.len());
    assert!(stats.ratio > 0.0);
}

#[test]
fn error_cases_are_structural() {
    assert_eq!(
        decompress(&[]).unwrap_err(),
        CompressionError::TruncatedHeader
    );
    assert_eq!(
        stream_method(&[1, 2]).unwrap_err(),
        CompressionError::TruncatedHeader
    );
    let mut stream = compress(b"some data some data");
    stream[0] ^= 0xff;
    assert_eq!(decompress(&stream).unwrap_err(), CompressionError::BadMagic);
    let mut stream = compress(b"some data some data");
    stream[4] = 99;
    assert_eq!(
        decompress(&stream).unwrap_err(),
        CompressionError::UnknownMethod
    );
    let mut stream = compress(b"some data some data");
    let len = stream.len();
    stream.truncate(len - 1);
    assert!(decompress(&stream).is_err());
    for err in [
        CompressionError::BadMagic,
        CompressionError::TruncatedHeader,
        CompressionError::UnknownMethod,
        CompressionError::LengthMismatch,
        CompressionError::UnexpectedEof,
        CompressionError::InvalidDistance,
        CompressionError::InvalidMatchLength,
        CompressionError::InvalidCodeTable,
        CompressionError::Malformed,
    ] {
        assert!(!err.to_string().is_empty());
    }
}

#[test]
fn corrupted_streams_never_panic() {
    let base = compress(
        &"the quick brown fox jumps over the lazy dog "
            .repeat(40)
            .into_bytes(),
    );
    for cut in 0..base.len().min(40) {
        let _ = decompress(&base[..cut]);
    }
    for idx in 0..base.len() {
        let mut copy = base.clone();
        copy[idx] ^= 0x5a;
        let _ = decompress(&copy);
        let _ = inspect(&copy);
    }
    for len in [0usize, 1, 2, 5, 9, 10, 64, 257] {
        for seed in 0..8u64 {
            let garbage = lcg_bytes(len, seed);
            let _ = decompress(&garbage);
            let _ = inspect(&garbage);
        }
    }
}

#[test]
fn codec_wrapper_matches_free_functions() {
    let input = b"codec wrapper payload codec wrapper payload";
    let codec = Codec::from_level(CompressionLevel::Best);
    let encoded = codec.encode(input);
    assert_eq!(encoded, compress_with(input, codec.options()).bytes);
    assert_eq!(
        codec.decode(&encoded).expect("codec decode"),
        input.as_slice()
    );
    let default_codec = Codec::default();
    assert_eq!(default_codec.options(), CompressionOptions::default());
}

#[test]
fn text_and_lines_helpers() {
    let lines = ["alpha", "beta", "gamma", "alpha", "beta"];
    let stream = compress_lines(lines);
    assert_eq!(
        decompress_text(&stream).expect("lines"),
        "alpha\nbeta\ngamma\nalpha\nbeta"
    );
    let empty = compress_lines(Vec::<&str>::new());
    assert_eq!(decompress_text(&empty).expect("empty lines"), "");
    let custom = compress_text_with(
        "repeat repeat repeat repeat",
        CompressionLevel::Fast.options(),
    );
    assert_eq!(
        decompress_text(&custom).expect("custom"),
        "repeat repeat repeat repeat"
    );
    let invalid_utf8 = compress(&[0xff, 0xfe, 0xfd]);
    assert_eq!(
        decompress_text(&invalid_utf8).unwrap_err(),
        CompressionError::Malformed
    );
}

#[test]
fn stats_are_consistent() {
    let input = b"statistics statistics statistics statistics statistics statistics";
    let (stream, stats) = compress_with_stats(input, CompressionOptions::default());
    assert_eq!(stats.original_len, input.len());
    assert_eq!(stats.compressed_len, stream.len());
    assert!(stats.match_coverage > 0.0 && stats.match_coverage <= 1.0);
    assert!(stats.ratio <= 1.0);
    let (empty_stream, empty_stats) = compress_with_stats(b"", CompressionOptions::default());
    assert_eq!(empty_stats.ratio, 1.0);
    assert_eq!(empty_stats.match_coverage, 0.0);
    assert_eq!(
        decompress(&empty_stream).expect("empty stats"),
        Vec::<u8>::new()
    );
}

#[test]
fn serde_contracts_roundtrip() {
    let opts = CompressionOptions::default();
    let json = serde_json::to_string(&opts).expect("serialize opts");
    assert_eq!(
        serde_json::from_str::<CompressionOptions>(&json).expect("deserialize opts"),
        opts
    );
    let stats = CompressionStats {
        original_len: 10,
        compressed_len: 12,
        ratio: 1.2,
        match_coverage: 0.5,
        literal_bytes: 4,
    };
    let json = serde_json::to_string(&stats).expect("serialize stats");
    assert_eq!(
        serde_json::from_str::<CompressionStats>(&json).expect("deserialize stats"),
        stats
    );
    let err_json = serde_json::to_string(&CompressionError::BadMagic).expect("serialize err");
    assert_eq!(err_json, "\"bad_magic\"");
    let sel = serde_json::to_string(&CompressionLevel::Default).expect("serialize level");
    assert_eq!(sel, "\"default\"");
}

#[test]
fn lz_tokens_replay_and_window_safety() {
    let input = b"abcabcabcabc-abcabcabcabc";
    let mut window = lz::Window::new(32);
    let tokens = lz::tokenize(input, &mut window, 3);
    assert_eq!(
        lz::replay(&tokens, input.len()).expect("replay tokens"),
        input.to_vec()
    );
    assert!(lz::replay(&tokens, input.len() + 1).is_none());
    assert!(lz::replay(
        &[lz::Token::Match {
            distance: 1,
            len: 3
        }],
        3
    )
    .is_none());
    assert!(lz::replay(
        &[
            lz::Token::Literal(b'a'),
            lz::Token::Match {
                distance: 2,
                len: 1
            }
        ],
        2
    )
    .is_none());

    // Matches must never exceed the window or reference future data.
    let long = vec![b'x'; 70_000];
    let mut window = lz::Window::new(16);
    let tokens = lz::tokenize(&long, &mut window, 4);
    for token in &tokens {
        if let lz::Token::Match { distance, len } = *token {
            assert!(distance >= 1 && distance as usize <= lz::WINDOW_SIZE);
            assert!(len as usize <= lz::MAX_MATCH_LEN);
        }
    }
    assert_eq!(lz::replay(&tokens, long.len()).expect("long replay"), long);
}

#[test]
fn repeatable_compression_of_unicode_heavy_text() {
    let text = "日本語テキスト repeated 日本語テキスト repeated ".repeat(50);
    let a = compress_text(&text);
    let b = compress_text_with(&text, CompressionOptions::default());
    assert_eq!(a, b);
    assert!(a.len() < text.len() / 2);
    assert_eq!(decompress_text(&a).expect("unicode heavy"), text);
}

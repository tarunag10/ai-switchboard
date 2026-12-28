use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

const EXPECTED_MANIFEST: &str = r#"[package]
name = "switchboard-cli"
version = "0.1.0"
description = "Read-only cross-platform CLI for AI Switchboard core contracts."
license = "MIT"
edition = "2021"
rust-version = "1.96"
publish = false

[[bin]]
name = "switchboard"
path = "src/main.rs"

[dependencies]
chrono = "0.4"
serde_json = "=1.0.157"
switchboard-core = { path = "../switchboard-core" }
switchboard-runtime = { path = "../switchboard-runtime" }
"#;

fn crate_root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

fn collect_rust_sources(directory: &Path, files: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(directory).expect("read source directory") {
        let path = entry.expect("source directory entry").path();
        if path.is_dir() {
            collect_rust_sources(&path, files);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            files.push(path);
        }
    }
}

// Git checkouts may convert LF to CRLF on Windows. Normalize only that
// representation difference; all other bytes must remain exact.
fn canonical_manifest(manifest: &str) -> String {
    manifest.replace("\r\n", "\n")
}

fn source_inventory(root: &Path, files: &[PathBuf]) -> BTreeSet<PathBuf> {
    files
        .iter()
        .map(|path| {
            path.strip_prefix(root)
                .expect("crate-relative source")
                .to_path_buf()
        })
        .collect()
}

fn reviewed_sources() -> BTreeSet<PathBuf> {
    // Compare native paths instead of lossy string or slash conversions,
    // which could conflate different filenames on Unix.
    BTreeSet::from([
        PathBuf::from("src").join("lib.rs"),
        PathBuf::from("src").join("main.rs"),
    ])
}

#[test]
fn manifest_is_exactly_the_reviewed_read_only_dependency_set() {
    let manifest = fs::read_to_string(crate_root().join("Cargo.toml")).expect("manifest");
    assert_eq!(canonical_manifest(&manifest), EXPECTED_MANIFEST);
    for forbidden in [
        "tauri", "tokio", "reqwest", "ureq", "hyper", "rusqlite", "dirs", "keyring", "libc", "nix",
        "clap",
    ] {
        assert!(
            !manifest.contains(forbidden),
            "forbidden dependency {forbidden}"
        );
    }
}

#[test]
fn production_source_has_no_file_process_network_or_provider_surface() {
    let mut files = Vec::new();
    collect_rust_sources(&crate_root().join("src"), &mut files);
    assert_eq!(source_inventory(crate_root(), &files), reviewed_sources());

    for path in files {
        let source = fs::read_to_string(&path).expect("production source");
        for forbidden in [
            "std::fs",
            "std::net",
            "Command::new",
            ".spawn(",
            "TcpStream",
            "TcpListener",
            "UdpSocket",
            "UnixStream",
            "tokio",
            "reqwest",
            "ureq",
            "hyper",
            "tauri",
            "unsafe {",
            "libc::",
            "nix::",
        ] {
            assert!(
                !source.contains(forbidden),
                "production source {} contains forbidden surface {forbidden}",
                path.display()
            );
        }
    }

    assert!(!crate_root().join("build.rs").exists());
}

#[test]
fn only_crlf_line_endings_are_accepted_as_equivalent() {
    let crlf = EXPECTED_MANIFEST.replace('\n', "\r\n");
    assert_eq!(canonical_manifest(&crlf), EXPECTED_MANIFEST);
    assert_ne!(
        canonical_manifest(&format!("{crlf}reqwest = \"0.13\"\r\n")),
        EXPECTED_MANIFEST
    );
    assert_ne!(canonical_manifest(&format!(" {crlf}")), EXPECTED_MANIFEST);
    assert_ne!(
        canonical_manifest(&EXPECTED_MANIFEST.replace('\n', "\r")),
        EXPECTED_MANIFEST
    );
}

#[test]
fn native_source_inventory_keeps_extra_or_missing_files_distinct() {
    let root = crate_root();
    let reviewed = [
        root.join("src").join("lib.rs"),
        root.join("src").join("main.rs"),
    ];
    assert_eq!(source_inventory(root, &reviewed), reviewed_sources());
    assert_ne!(source_inventory(root, &reviewed[..1]), reviewed_sources());
    let mut extra = reviewed.to_vec();
    extra.push(root.join("src").join("nested").join("main.rs"));
    assert_ne!(source_inventory(root, &extra), reviewed_sources());
    #[cfg(unix)]
    assert_ne!(
        source_inventory(root, &[root.join("src\\lib.rs"), reviewed[1].clone()]),
        reviewed_sources()
    );
}

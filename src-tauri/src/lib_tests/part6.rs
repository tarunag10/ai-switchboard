use super::*;

#[test]
fn readyz_failure_has_core_unhealthy_ignores_upstream_only() {
    assert!(readyz_failure_has_core_unhealthy("http_503:memory"));
    assert!(readyz_failure_has_core_unhealthy(
        "http_503:upstream,memory"
    ));
    assert!(readyz_failure_has_core_unhealthy(
        "http_503:startup,upstream"
    ));
    assert!(!readyz_failure_has_core_unhealthy("http_503:upstream"));
    assert!(!readyz_failure_has_core_unhealthy("http_503"));
    assert!(!readyz_failure_has_core_unhealthy("ok"));
    assert!(!readyz_failure_has_core_unhealthy("timeout"));
}

#[test]
fn cpu_rate_indicates_burn_separates_spin_from_boundary_tick() {
    // Real spin: ~1 CPU-sec per wall-sec over the window.
    assert!(cpu_rate_indicates_burn(100, 104, 4.0));
    // Lone boundary tick: a single +1 over a ~4s window is rate 0.25.
    assert!(!cpu_rate_indicates_burn(100, 101, 4.0));
    // Idle: counter flat.
    assert!(!cpu_rate_indicates_burn(100, 100, 4.0));
    // Exactly at the 0.5 threshold does not count (strictly greater).
    assert!(!cpu_rate_indicates_burn(100, 102, 4.0));
    assert!(cpu_rate_indicates_burn(100, 103, 4.0));
}

#[test]
fn cpu_rate_indicates_burn_guards_degenerate_inputs() {
    // Zero elapsed: avoid divide-by-zero, report not burning.
    assert!(!cpu_rate_indicates_burn(100, 200, 0.0));
    // `ps` counter going backwards (pid reuse / sampling skew): saturating
    // sub yields 0, not a panic or huge rate.
    assert!(!cpu_rate_indicates_burn(200, 100, 4.0));
}

#[test]
fn extract_llm_failure_warnings_returns_none_for_clean_stderr() {
    let stderr =
        "2026-05-04 09:00:00,000 - headroom.learn.analyzer - INFO - using claude CLI backend\n";
    assert!(extract_llm_failure_warnings(stderr).is_none());
}

#[test]
fn extract_llm_failure_warnings_extracts_single_timeout() {
    let stderr = "2026-05-03 22:18:50,070 - headroom.learn.analyzer - WARNING - LLM analysis failed: `claude -p` did not respond within 120s. Check network connectivity or try a different backend with --model <litellm-model-name>.\n";
    let extracted = extract_llm_failure_warnings(stderr).expect("warning extracted");
    assert!(extracted.starts_with("LLM analysis failed:"));
    assert!(extracted.contains("did not respond within 120s"));
}

#[test]
fn extract_llm_failure_warnings_joins_multiple_lines() {
    let stderr = "\
2026-05-03 22:18:50,070 - headroom.learn.analyzer - WARNING - LLM analysis failed: `claude -p` did not respond within 120s.
2026-05-03 22:20:50,749 - headroom.learn.analyzer - WARNING - LLM analysis failed: `claude -p` did not respond within 120s.
";
    let extracted = extract_llm_failure_warnings(stderr).expect("warnings extracted");
    assert_eq!(extracted.matches("LLM analysis failed:").count(), 2);
    assert!(extracted.contains('\n'));
}

#[test]
fn classify_bootstrap_failure_flags_github_504_as_network() {
    // Mirrors the reqwest chain produced when error_for_status hits a 504 on
    // a GitHub release asset (the install_rtk download path).
    let err = anyhow::anyhow!(
        "HTTP status server error (504 Gateway Time-out) for url \
         (https://github.com/rtk-ai/rtk/releases/download/v0.42.0/rtk-aarch64-apple-darwin.tar.gz)"
    )
    .context("downloading https://github.com/rtk-ai/rtk/releases/download/v0.42.0/rtk-aarch64-apple-darwin.tar.gz");
    assert!(matches!(
        classify_bootstrap_failure(&err),
        BootstrapFailureKind::NetworkDownload
    ));
}

#[test]
fn is_network_download_signal_matches_transient_failures() {
    for sample in [
        "HTTP status server error (504 Gateway Time-out)",
        "error sending request for url (https://pypi.org/...)",
        "tcp connect error: Connection refused (os error 61)",
        "dns error: failed to lookup address information",
        "operation timed out",
    ] {
        assert!(is_network_download_signal(sample), "should match: {sample}");
    }
}

#[test]
fn is_network_download_signal_ignores_config_failures() {
    assert!(!is_network_download_signal("CERTIFICATE_VERIFY_FAILED"));
    assert!(!is_network_download_signal(
        "No usable temporary directory found"
    ));
    assert!(!is_network_download_signal(
        "checksum mismatch for ...: expected abc, got def"
    ));
}

// Endpoint-protection signature matcher: kept conservative on purpose, so
// every match here represents a pattern we believe is high-confidence AV/
// EDR interference. Adding looser patterns dilutes the user-facing hint.

#[test]
fn is_endpoint_protection_signal_matches_code_signature_failures() {
    assert!(is_endpoint_protection_signal(
        "dyld[1234]: code signature invalid for '/path/to/_mmh3.so'"
    ));
    assert!(is_endpoint_protection_signal(
        "ERROR: code signature could not be verified for headroom_core"
    ));
}

#[test]
fn is_endpoint_protection_signal_matches_dlopen_not_permitted() {
    let raw = "ImportError: dlopen(/Users/x/site-packages/torch/lib/libtorch.dylib, 0x0006): \
               tried: '/Users/x/site-packages/torch/lib/libtorch.dylib' (operation not permitted)";
    assert!(is_endpoint_protection_signal(raw));

    // "Library not loaded" variant of the same dyld error.
    let raw2 = "Library not loaded: @rpath/libonnxruntime.dylib \
                Reason: tried: '...' (operation not permitted)";
    assert!(is_endpoint_protection_signal(raw2));
}

#[test]
fn is_endpoint_protection_signal_matches_sigkill_signatures() {
    assert!(is_endpoint_protection_signal(
        "command exited with signal=9 (no stderr)"
    ));
    assert!(is_endpoint_protection_signal("headroom: Killed: 9"));
    assert!(is_endpoint_protection_signal(
        "exit code 137 from /venv/bin/python -m headroom.proxy.server"
    ));
}

#[test]
fn is_endpoint_protection_signal_matches_fresh_so_permission_denial() {
    assert!(is_endpoint_protection_signal(
        "open() Operation not permitted on /Users/x/site-packages/mmh3.cpython-312-darwin.so"
    ));
    assert!(is_endpoint_protection_signal(
        "Operation not permitted: cannot exec /venv/lib/libtorch_python.dylib"
    ));
}

#[test]
fn is_endpoint_protection_signal_does_not_overmatch_benign_errors() {
    // Bare "killed" with no signal marker — could be OOM, user pkill, etc.
    assert!(!is_endpoint_protection_signal(
        "process killed before completing"
    ));
    // "Library not loaded" without the "not permitted" gate — ordinary
    // missing-dep error, very common during dev.
    assert!(!is_endpoint_protection_signal(
        "Library not loaded: @rpath/libfoo.dylib — Reason: image not found"
    ));
    // "Operation not permitted" without a fresh-extension context — could
    // be any random filesystem permission issue.
    assert!(!is_endpoint_protection_signal(
        "Operation not permitted on /private/var/db/foo.txt"
    ));
    // Generic network/disk errors must not falsely trigger.
    assert!(!is_endpoint_protection_signal(
        "Could not resolve host: pypi.org"
    ));
    assert!(!is_endpoint_protection_signal("ENOSPC: no space left"));
}

#[test]
fn is_disk_full_signal_matches_pip_enospc_failures() {
    assert!(is_disk_full_signal(
        "ERROR: Could not install packages due to an OSError: [Errno 28] No space left on device"
    ));
    assert!(is_disk_full_signal(
        "OSError: [Errno 28] No space left on device"
    ));
    assert!(is_disk_full_signal("ENOSPC: no space left"));
    assert!(is_disk_full_signal("disk full"));
    // Case-insensitive.
    assert!(is_disk_full_signal("NO SPACE LEFT ON DEVICE"));
}

#[test]
fn is_disk_full_signal_does_not_overmatch() {
    assert!(!is_disk_full_signal("network unreachable"));
    assert!(!is_disk_full_signal("permission denied"));
    assert!(!is_disk_full_signal("Could not resolve host: pypi.org"));
}

#[test]
fn classify_upgrade_error_returns_endpoint_protection_hint_before_other_classifiers() {
    // Even when the error contains a "network" keyword (which would
    // otherwise hit the network classifier), the AV signal wins because
    // it's a more specific match for the actual cause.
    let err = anyhow::anyhow!("network unreachable during install — child exited with signal=9");
    let hint = classify_upgrade_error(&err).expect("must classify");
    assert!(
        hint.contains("endpoint protection"),
        "expected EDR hint, got: {hint}"
    );
}

#[test]
fn load_release_readiness_report_reads_json_when_present() {
    let path = std::env::temp_dir().join(format!(
        "mac-ai-switchboard-release-readiness-{}.json",
        std::process::id()
    ));
    std::fs::write(&path, r#"{"status":"blocked"}"#).unwrap();

    let payload = crate::release_evidence::load_release_readiness_report_from(&path).unwrap();

    assert_eq!(payload.report_path, path.to_string_lossy());
    assert_eq!(
        payload
            .report
            .unwrap()
            .get("status")
            .and_then(Value::as_str),
        Some("blocked")
    );

    let _ = std::fs::remove_file(path);
}

#[test]
fn load_release_readiness_report_tolerates_missing_file() {
    let path = std::env::temp_dir().join(format!(
        "mac-ai-switchboard-missing-release-readiness-{}.json",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&path);

    let payload = crate::release_evidence::load_release_readiness_report_from(&path).unwrap();

    assert_eq!(payload.report_path, path.to_string_lossy());
    assert!(payload.report.is_none());
}

#[test]
fn release_evidence_command_rejects_unallowlisted_commands() {
    let err = crate::release_evidence::run_release_evidence_command("build-mac-dmg".to_string())
        .unwrap_err();

    assert!(
        err.contains(
            "enabled only for static-preflight, desktop-validation, local-dmg-build-install, local-installed-smoke, local-mode-relaunch-smoke, rollback-center-validation, doctor-repair-validation, uninstall-validation, repo-intelligence-validation, repo-memory-mcp-validation, local-only-network-validation, and release-report"
        ),
        "unexpected error: {err}"
    );
}

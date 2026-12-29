use super::*;

#[test]
fn tracker_observe_called_updates_hourly_savings_even_with_history_present() {
    // Regression: tracker.observe() must be called regardless of whether native
    // history is available, so that hourly buckets stay current.
    let today = chrono::Local::now();
    let hp = |hour: u32, total: u64| -> HeadroomSavingsHistoryPoint {
        history_point_at(today.year(), today.month(), today.day(), hour, total)
    };
    let mut tracker = make_tracker();

    // First observation: 1_000 tokens saved, history shows 0→1_000 across hours 9→10.
    tracker.observe(&HeadroomDashboardStats {
        output_reduction: None,
        session_requests: Some(1),
        session_estimated_savings_usd: Some(1.0),
        session_estimated_tokens_saved: Some(1_000),
        session_savings_pct: Some(30.0),
        session_actual_cost_usd: Some(0.5),
        session_total_tokens_sent: Some(3_000),
        savings_history: vec![hp(9, 0), hp(10, 1_000)],
        ..Default::default()
    });
    let total_first: u64 = tracker
        .hourly_savings()
        .iter()
        .map(|p| p.estimated_tokens_saved)
        .sum();

    // Second observation: 3_000 tokens saved, history adds hour 11.
    tracker.observe(&HeadroomDashboardStats {
        output_reduction: None,
        session_requests: Some(3),
        session_estimated_savings_usd: Some(3.0),
        session_estimated_tokens_saved: Some(3_000),
        session_savings_pct: Some(30.0),
        session_actual_cost_usd: Some(1.5),
        session_total_tokens_sent: Some(9_000),
        savings_history: vec![hp(9, 0), hp(10, 1_000), hp(11, 3_000)],
        ..Default::default()
    });
    let total_second: u64 = tracker
        .hourly_savings()
        .iter()
        .map(|p| p.estimated_tokens_saved)
        .sum();

    assert!(
        total_second > total_first,
        "hourly savings should grow with each observe call: first={total_first} second={total_second}"
    );
}

#[test]
fn repo_memory_mcp_supervision_distinguishes_stale_active_state() {
    let current_pid = 42;
    let healthy_service = crate::models::RepoMemoryMcpServiceStatus {
        managed_by_app: true,
        read_only: true,
        transport: "stdio".to_string(),
        command: "node repo-intelligence.mjs --mcp-serve".to_string(),
        descriptor_path: "/tmp/repo-memory.json".to_string(),
        descriptor_present: true,
        script_path: "/tmp/repo-intelligence.mjs".to_string(),
        script_present: true,
        node_available: true,
        healthy: true,
        issues: Vec::new(),
    };
    let active = super::super::repo_memory_mcp::RepoMemoryMcpSessionState {
        active: true,
        last_started_at: None,
        last_checked_at: None,
        supervision_status: None,
        supervisor_pid: None,
        ..Default::default()
    };
    assert_eq!(
        super::super::repo_memory_mcp::repo_memory_mcp_supervision_status(
            &active,
            Some(true),
            current_pid,
            Some(&healthy_service)
        ),
        "active"
    );
    assert_eq!(
        super::super::repo_memory_mcp::repo_memory_mcp_supervision_status(
            &active,
            Some(false),
            current_pid,
            Some(&healthy_service)
        ),
        "stale_config"
    );
    assert_eq!(
        super::super::repo_memory_mcp::repo_memory_mcp_supervision_status(
            &active,
            None,
            current_pid,
            Some(&healthy_service)
        ),
        "unknown_active"
    );

    let broken_service = crate::models::RepoMemoryMcpServiceStatus {
        script_present: false,
        healthy: false,
        issues: vec!["script_missing".to_string()],
        ..healthy_service.clone()
    };
    assert!(!super::super::repo_memory_mcp::repo_memory_mcp_service_healthy(Some(&broken_service)));
    assert_eq!(broken_service.issues, vec!["script_missing"]);
    assert_eq!(
        super::super::repo_memory_mcp::repo_memory_mcp_supervision_status(
            &active,
            Some(true),
            current_pid,
            Some(&broken_service)
        ),
        "service_unhealthy"
    );

    let verified_this_process = super::super::repo_memory_mcp::RepoMemoryMcpSessionState {
        active: true,
        last_started_at: None,
        last_checked_at: None,
        supervision_status: Some("verified_active".to_string()),
        supervisor_pid: Some(current_pid),
        ..Default::default()
    };
    assert_eq!(
        super::super::repo_memory_mcp::repo_memory_mcp_supervision_status(
            &verified_this_process,
            Some(true),
            current_pid,
            Some(&healthy_service)
        ),
        "verified_active"
    );

    let relaunch_pending = super::super::repo_memory_mcp::RepoMemoryMcpSessionState {
        relaunch_survival_status: Some("pending".into()),
        ..verified_this_process.clone()
    };
    assert_eq!(
        super::super::repo_memory_mcp::repo_memory_mcp_supervision_status(
            &relaunch_pending,
            Some(true),
            current_pid,
            Some(&healthy_service)
        ),
        "relaunch_pending"
    );

    let relaunch_failed = super::super::repo_memory_mcp::RepoMemoryMcpSessionState {
        relaunch_survival_status: Some("failed".into()),
        active: false,
        ..verified_this_process.clone()
    };
    assert_eq!(
        super::super::repo_memory_mcp::repo_memory_mcp_supervision_status(
            &relaunch_failed,
            Some(true),
            current_pid,
            Some(&healthy_service)
        ),
        "relaunch_failed"
    );

    let stale_health = super::super::repo_memory_mcp::RepoMemoryMcpSessionState {
        last_checked_at: Some(
            Utc::now()
                - chrono::Duration::seconds(
                    super::super::repo_memory_mcp::REPO_MEMORY_MCP_STALE_AFTER_SECS + 1,
                ),
        ),
        ..verified_this_process.clone()
    };
    assert_eq!(
        super::super::repo_memory_mcp::repo_memory_mcp_supervision_status(
            &stale_health,
            Some(true),
            current_pid,
            Some(&healthy_service)
        ),
        "stale_health"
    );

    let verified_previous_process = super::super::repo_memory_mcp::RepoMemoryMcpSessionState {
        active: true,
        last_started_at: None,
        last_checked_at: None,
        supervision_status: Some("verified_active".to_string()),
        supervisor_pid: Some(current_pid + 1),
        ..Default::default()
    };
    assert_eq!(
        super::super::repo_memory_mcp::repo_memory_mcp_supervision_status(
            &verified_previous_process,
            Some(true),
            current_pid,
            Some(&healthy_service)
        ),
        "restart_required"
    );

    let stopped = super::super::repo_memory_mcp::RepoMemoryMcpSessionState::default();
    assert_eq!(
        super::super::repo_memory_mcp::repo_memory_mcp_supervision_status(
            &stopped,
            Some(true),
            current_pid,
            Some(&healthy_service)
        ),
        "configured"
    );
    assert_eq!(
        super::super::repo_memory_mcp::repo_memory_mcp_supervision_status(
            &stopped,
            Some(false),
            current_pid,
            Some(&healthy_service)
        ),
        "needs_attention"
    );
}

#[test]
fn repo_memory_mcp_supervision_due_requires_current_active_verified_session() {
    let current_pid = 42;
    let now = Utc
        .with_ymd_and_hms(2026, 6, 30, 10, 0, 0)
        .single()
        .unwrap();
    let stale_check = Some(
        now - chrono::Duration::seconds(
            super::super::repo_memory_mcp::REPO_MEMORY_MCP_SUPERVISION_INTERVAL_SECS + 1,
        ),
    );
    let fresh_check = Some(now - chrono::Duration::seconds(60));
    let active = super::super::repo_memory_mcp::RepoMemoryMcpSessionState {
        active: true,
        last_started_at: Some(now - chrono::Duration::minutes(30)),
        last_checked_at: stale_check,
        supervision_status: Some("verified_active".to_string()),
        supervisor_pid: Some(current_pid),
        ..Default::default()
    };

    assert!(
        super::super::repo_memory_mcp::repo_memory_mcp_supervision_due(
            &active,
            Some(true),
            current_pid,
            now
        )
    );

    let fresh = super::super::repo_memory_mcp::RepoMemoryMcpSessionState {
        last_checked_at: fresh_check,
        ..active.clone()
    };
    assert!(
        !super::super::repo_memory_mcp::repo_memory_mcp_supervision_due(
            &fresh,
            Some(true),
            current_pid,
            now
        )
    );

    let previous_process = super::super::repo_memory_mcp::RepoMemoryMcpSessionState {
        supervisor_pid: Some(current_pid + 1),
        ..active.clone()
    };
    assert!(
        super::super::repo_memory_mcp::repo_memory_mcp_supervision_due(
            &previous_process,
            Some(true),
            current_pid,
            now
        )
    );

    let not_configured =
        super::super::repo_memory_mcp::RepoMemoryMcpSessionState { ..active.clone() };
    assert!(
        !super::super::repo_memory_mcp::repo_memory_mcp_supervision_due(
            &not_configured,
            Some(false),
            current_pid,
            now
        )
    );
}

#[test]
fn headroom_stats_snapshot_records_measured_attribution() {
    let mut tracker = make_tracker();
    let stats = HeadroomDashboardStats {
        session_requests: Some(4),
        session_estimated_savings_usd: Some(0.0),
        session_estimated_tokens_saved: Some(2_500),
        session_savings_pct: Some(25.0),
        session_actual_cost_usd: Some(0.0),
        session_total_tokens_sent: Some(7_500),
        savings_history: Vec::new(),
        output_reduction: None,
        ..Default::default()
    };

    super::super::maybe_append_measured_headroom_attribution(&mut tracker, &stats)
        .expect("record measured event");
    let events = tracker.attribution_events();
    let event = events.last().expect("measured event");

    assert_eq!(event.source, SavingsAttributionSource::HeadroomEngine);
    assert_eq!(event.confidence, SavingsAttributionConfidence::Measured);
    assert_eq!(event.delta_tokens_saved, 2_500);
    assert_eq!(event.total_tokens_sent, 7_500);
    assert_eq!(event.request_delta, 4);
    assert!(event
        .evidence
        .join(" ")
        .contains("10000 before to 7500 after"));
}

#[test]
fn headroom_stats_snapshot_skips_measured_attribution_without_real_counts() {
    let mut tracker = make_tracker();
    let stats = HeadroomDashboardStats {
        session_requests: Some(0),
        session_estimated_savings_usd: Some(0.0),
        session_estimated_tokens_saved: Some(2_500),
        session_savings_pct: Some(25.0),
        session_actual_cost_usd: Some(0.0),
        session_total_tokens_sent: Some(7_500),
        savings_history: Vec::new(),
        output_reduction: None,
        ..Default::default()
    };

    super::super::maybe_append_measured_headroom_attribution(&mut tracker, &stats)
        .expect("skip measured event");
    assert!(tracker.attribution_events().is_empty());
}

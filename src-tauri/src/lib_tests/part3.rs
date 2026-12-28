use super::*;

#[test]
fn resolve_release_updater_config_errors_when_pubkey_missing() {
    let err = resolve_release_updater_config(
        "0.3.0",
        false,
        None,
        Some("https://stable.example.com/latest.json"),
        None,
        false,
    )
    .expect_err("missing pubkey error");
    assert!(err.contains("HEADROOM_UPDATER_PUBLIC_KEY"));
}

#[test]
fn resolve_release_updater_config_errors_when_endpoints_missing() {
    let err = resolve_release_updater_config(
        "0.3.0",
        false,
        Some(TEST_UPDATER_PUBLIC_KEY),
        None,
        None,
        false,
    )
    .expect_err("missing endpoints error");
    assert!(err.contains("HEADROOM_UPDATER_ENDPOINTS"));
}

#[test]
fn updater_release_config_accepts_explicit_feed() {
    let config = build_release_updater_config(
        TEST_UPDATER_PUBLIC_KEY,
        "https://updates.example.com/latest.json",
    )
    .expect("explicit updater config");

    assert_eq!(config.pubkey, TEST_UPDATER_PUBLIC_KEY);
    assert_eq!(config.endpoints.len(), 1);
    assert_eq!(
        config.endpoints[0].as_str(),
        "https://updates.example.com/latest.json"
    );
}

#[test]
fn app_update_notification_body_mentions_the_target_version() {
    assert_eq!(
        app_update_notification_body("0.3.0"),
        "AI Switchboard for Mac 0.3.0 is ready to install. Open AI Switchboard for Mac to review the release and install it."
    );
    assert_eq!(
        app_update_notification_body("   "),
        "An AI Switchboard for Mac update is ready to install. Open AI Switchboard for Mac to review the release and install it."
    );
}

#[test]
fn macos_notifications_do_not_wait_for_clicks() {
    let source = include_str!("../runtime_helpers.rs");
    let start = source
        .find("#[cfg(target_os = \"macos\")]\npub(crate) fn show_notification_impl")
        .expect("macOS notification implementation exists");
    let rest = &source[start..];
    let end = rest
        .find("\n#[cfg(not(target_os = \"macos\"))]")
        .expect("non-macOS notification implementation follows macOS implementation");
    let macos_impl = &rest[..end];

    assert!(
        macos_impl.contains(".asynchronous(true)"),
        "macOS notifications must be fire-and-forget so they do not spin a click-wait run loop"
    );
    assert!(
        !macos_impl.contains(".wait_for_click("),
        "wait_for_click caused Headroom to hold a full CPU core while notifications were pending"
    );
}

#[test]
fn store_checked_update_tracks_available_update_metadata() {
    let pending = Mutex::new(None);
    let metadata = sample_available_update("0.3.0");

    let result = store_checked_update(
        Ok(Some(FakePendingUpdate {
            metadata: metadata.clone(),
            install_result: Ok(()),
        })),
        &pending,
    )
    .expect("available update");

    assert_eq!(result, Some(metadata.clone()));
    let stored = pending.lock();
    assert_eq!(
        stored.as_ref().expect("pending update").metadata(),
        metadata
    );
}

#[test]
fn store_checked_update_clears_pending_update_when_feed_is_current() {
    let pending = Mutex::new(Some(FakePendingUpdate {
        metadata: sample_available_update("0.3.0"),
        install_result: Ok(()),
    }));

    let result = store_checked_update::<FakePendingUpdate>(Ok(None), &pending).expect("no update");

    assert_eq!(result, None);
    assert!(pending.lock().is_none());
}

#[test]
fn store_checked_update_preserves_pending_update_when_check_errors() {
    let existing = sample_available_update("0.3.0");
    let pending = Mutex::new(Some(FakePendingUpdate {
        metadata: existing.clone(),
        install_result: Ok(()),
    }));

    let error = store_checked_update::<FakePendingUpdate>(Err("feed unavailable".into()), &pending)
        .expect_err("check failure should bubble up");

    assert_eq!(error, "feed unavailable");
    let stored = pending.lock();
    assert_eq!(
        stored.as_ref().expect("pending update").metadata(),
        existing
    );
}

#[test]
fn install_pending_update_requires_a_checked_update() {
    let pending = Mutex::new(None::<FakePendingUpdate>);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");

    let error = runtime
        .block_on(install_pending_update(
            &pending,
            noop_app_update_progress_emitter(),
        ))
        .expect_err("missing update should fail");

    assert_eq!(error, "No downloaded update is ready to install.");
}

#[test]
fn install_pending_update_runs_the_installer_and_clears_the_slot() {
    let pending = Mutex::new(Some(FakePendingUpdate {
        metadata: sample_available_update("0.3.0"),
        install_result: Ok(()),
    }));
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");

    runtime
        .block_on(install_pending_update(
            &pending,
            noop_app_update_progress_emitter(),
        ))
        .expect("install succeeds");

    assert!(pending.lock().is_none());
}

#[test]
fn install_pending_update_forwards_progress_to_emitter() {
    struct ProgressEmittingFake {
        metadata: AvailableAppUpdate,
        events: Vec<AppUpdateProgress>,
    }

    impl InstallableAppUpdate for ProgressEmittingFake {
        fn metadata(&self) -> AvailableAppUpdate {
            self.metadata.clone()
        }

        fn install(
            &mut self,
            progress: AppUpdateProgressEmitter,
        ) -> InstallPendingUpdateFuture<'_> {
            Box::pin(async move {
                for event in self.events.clone() {
                    progress(event);
                }
                Ok(())
            })
        }
    }

    let pending = Mutex::new(Some(ProgressEmittingFake {
        metadata: sample_available_update("0.3.0"),
        events: vec![
            AppUpdateProgress::Downloading {
                downloaded: 1_024,
                total: Some(2_048),
            },
            AppUpdateProgress::Downloading {
                downloaded: 2_048,
                total: Some(2_048),
            },
            AppUpdateProgress::Installing,
        ],
    }));
    let captured: Arc<Mutex<Vec<AppUpdateProgress>>> = Arc::new(Mutex::new(Vec::new()));
    let captured_for_emit = Arc::clone(&captured);
    let emitter: AppUpdateProgressEmitter = Arc::new(move |event| {
        captured_for_emit.lock().push(event);
    });

    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");

    runtime
        .block_on(install_pending_update(&pending, emitter))
        .expect("install succeeds");

    let events = captured.lock().clone();
    assert_eq!(
        events,
        vec![
            AppUpdateProgress::Downloading {
                downloaded: 1_024,
                total: Some(2_048),
            },
            AppUpdateProgress::Downloading {
                downloaded: 2_048,
                total: Some(2_048),
            },
            AppUpdateProgress::Installing,
        ]
    );
}

#[test]
fn app_update_progress_serializes_with_phase_tag() {
    let downloading = serde_json::to_value(&AppUpdateProgress::Downloading {
        downloaded: 1024,
        total: Some(4096),
    })
    .expect("serialize downloading");
    assert_eq!(
        downloading,
        serde_json::json!({
            "phase": "downloading",
            "downloaded": 1024,
            "total": 4096,
        })
    );

    let installing =
        serde_json::to_value(&AppUpdateProgress::Installing).expect("serialize installing");
    assert_eq!(installing, serde_json::json!({ "phase": "installing" }));

    let unknown_total = serde_json::to_value(&AppUpdateProgress::Downloading {
        downloaded: 512,
        total: None,
    })
    .expect("serialize downloading with unknown total");
    assert_eq!(
        unknown_total,
        serde_json::json!({
            "phase": "downloading",
            "downloaded": 512,
            "total": null,
        })
    );
}

#[test]
fn install_pending_update_failure_restores_retryable_pending_update() {
    let pending = Mutex::new(Some(FakePendingUpdate {
        metadata: sample_available_update("0.3.0"),
        install_result: Err("signature mismatch".into()),
    }));
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");

    let error = runtime
        .block_on(install_pending_update(
            &pending,
            noop_app_update_progress_emitter(),
        ))
        .expect_err("install failure");

    assert_eq!(error, "signature mismatch");
    assert_eq!(
        pending
            .lock()
            .as_ref()
            .expect("failed update remains retryable")
            .metadata()
            .version,
        "0.3.0"
    );
}

#[test]
fn install_pending_update_retries_same_update_after_transient_failure() {
    struct RetryOnceUpdate {
        metadata: AvailableAppUpdate,
        attempts: usize,
    }

    impl InstallableAppUpdate for RetryOnceUpdate {
        fn metadata(&self) -> AvailableAppUpdate {
            self.metadata.clone()
        }

        fn install(
            &mut self,
            _progress: AppUpdateProgressEmitter,
        ) -> InstallPendingUpdateFuture<'_> {
            Box::pin(async move {
                self.attempts += 1;
                if self.attempts == 1 {
                    Err("transient install failure".to_string())
                } else {
                    Ok(())
                }
            })
        }
    }

    let pending = Mutex::new(Some(RetryOnceUpdate {
        metadata: sample_available_update("0.3.0"),
        attempts: 0,
    }));
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");

    runtime
        .block_on(install_pending_update(
            &pending,
            noop_app_update_progress_emitter(),
        ))
        .expect_err("first install attempt fails");
    assert_eq!(pending.lock().as_ref().unwrap().attempts, 1);

    runtime
        .block_on(install_pending_update(
            &pending,
            noop_app_update_progress_emitter(),
        ))
        .expect("same pending update succeeds on retry");
    assert!(pending.lock().is_none());
}

#[test]
fn tray_window_position_clamps_to_right_monitor_edge() {
    let target = compute_tray_window_position(
        PhysicalRect {
            x: 1430,
            y: 0,
            width: 24,
            height: 24,
        },
        PhysicalSize::new(760, 560),
        Some(MonitorBounds {
            x: 0,
            y: 0,
            width: 1440,
            height: 900,
        }),
    );

    assert_eq!(target.x, 680);
    assert_eq!(target.y, 34);
}

#[test]
fn tray_window_position_moves_above_when_bottom_would_overflow() {
    let target = compute_tray_window_position(
        PhysicalRect {
            x: 500,
            y: 730,
            width: 24,
            height: 24,
        },
        PhysicalSize::new(760, 560),
        Some(MonitorBounds {
            x: 0,
            y: 0,
            width: 1440,
            height: 900,
        }),
    );

    assert_eq!(target.x, 132);
    assert_eq!(target.y, 160);
}

#[test]
fn logical_tray_rects_are_converted_with_scale_factor() {
    let rect = Rect {
        position: Position::Logical(LogicalPosition::new(100.0, 20.0)),
        size: Size::Logical(LogicalSize::new(12.0, 12.0)),
    };

    let physical = physical_rect_from_rect(rect, 2.0);

    assert_eq!(
        physical,
        PhysicalRect {
            x: 200,
            y: 40,
            width: 24,
            height: 24,
        }
    );
}

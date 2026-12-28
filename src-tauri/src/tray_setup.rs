use super::*;

pub(crate) fn setup_tray(app: &AppHandle) -> tauri::Result<()> {
    let show =
        tauri::menu::MenuItem::with_id(app, "show", "Show AI Switchboard", true, None::<&str>)?;
    let release_readiness = tauri::menu::MenuItem::with_id(
        app,
        "release-readiness",
        "Release Readiness",
        true,
        None::<&str>,
    )?;
    let rollback_center = tauri::menu::MenuItem::with_id(
        app,
        "rollback-center",
        "Rollback Center",
        true,
        None::<&str>,
    )?;
    let run_doctor =
        tauri::menu::MenuItem::with_id(app, "run-doctor", "Run Doctor", true, None::<&str>)?;
    let restart_optimizer = tauri::menu::MenuItem::with_id(
        app,
        "restart-optimizer",
        "Restart Optimizer",
        true,
        None::<&str>,
    )?;
    let quit =
        tauri::menu::MenuItem::with_id(app, "quit", "Quit AI Switchboard", true, None::<&str>)?;
    let separator = tauri::menu::PredefinedMenuItem::separator(app)?;
    let menu = tauri::menu::Menu::with_items(
        app,
        &[
            &show,
            &run_doctor,
            &restart_optimizer,
            &release_readiness,
            &rollback_center,
            &separator,
            &quit,
        ],
    )?;
    let popup_menu = menu.clone();
    let mut tray_builder = tauri::tray::TrayIconBuilder::with_id("headroom-tray")
        .menu(&menu)
        .icon_as_template(false)
        .tooltip("AI Switchboard")
        .show_menu_on_left_click(false)
        .on_tray_icon_event(move |tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                let _ = toggle_main_window(tray.app_handle());
            }

            if let TrayIconEvent::Click {
                button: MouseButton::Right,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                let app = tray.app_handle();
                let window = app
                    .get_webview_window("main")
                    .or_else(|| app.get_webview_window("launcher"));

                if let Some(window) = window {
                    let _ = window.popup_menu(&popup_menu);
                }
            }
        })
        .on_menu_event(|app, event| match event.id.as_ref() {
            "show" => {
                if onboarding_complete(app) {
                    let _ = hide_launcher_window(app);
                    let _ = show_main_window(app);
                    let app_bg = app.clone();
                    std::thread::spawn(move || ensure_runtime_ready_for_tray(&app_bg));
                } else {
                    let _ = show_launcher_window(app);
                }
            }
            "run-doctor" | "release-readiness" | "rollback-center" => {
                if onboarding_complete(app) {
                    let _ = hide_launcher_window(app);
                    let _ = show_main_window(app);
                    let _ = app.emit(
                        "notification-clicked",
                        serde_json::json!({ "action": event.id.as_ref() }),
                    );
                } else {
                    let _ = show_launcher_window(app);
                }
            }
            "restart-optimizer" => {
                let app = app.clone();
                tauri::async_runtime::spawn(async move {
                    if let Err(err) = force_restart_headroom(app).await {
                        log::warn!("tray: optimizer restart failed: {err}");
                    }
                });
            }
            "quit" => {
                exit_headroom(app, QuitSource::TrayMenu);
            }
            _ => {}
        });

    if let Some(icon) = app.default_window_icon() {
        tray_builder = tray_builder.icon(icon.clone());
    }

    tray_builder.build(app)?;

    Ok(())
}

pub(crate) fn spawn_tray_runtime_icon_updater(app: AppHandle) {
    let icons = match tray_runtime::build_tray_runtime_icons() {
        Ok(icons) => icons,
        Err(err) => {
            sentry::capture_message(
                &format!("failed to build runtime tray icons: {err}"),
                sentry::Level::Warning,
            );
            return;
        }
    };

    std::thread::spawn(move || {
        let mut frame_index = 0usize;
        let mut last_non_booting: Option<tray_runtime::TrayRuntimeVisual> = None;
        let mut last_displayed_dollars: Option<u32> = None;
        let mut last_tooltip: Option<String> = None;
        let mut unhealthy_streak: u8 = 0;
        let mut last_connector_check = std::time::Instant::now()
            .checked_sub(std::time::Duration::from_secs(60))
            .unwrap_or_else(std::time::Instant::now);
        let mut cached_connector_enabled: bool =
            client_adapters::is_claude_code_enabled() || client_adapters::is_codex_enabled();

        loop {
            // Re-check connectors at most every ~2s, regardless of whether the
            // tick rate is booting-fast (260ms) or idle-slow (1500ms). Time-based
            // instead of tick-count based so the cadence stays correct across the
            // adaptive sleep below. "Connected" means any supported connector
            // (Claude Code or Codex) is routing through Headroom.
            if last_connector_check.elapsed() >= std::time::Duration::from_secs(2) {
                cached_connector_enabled = client_adapters::is_claude_code_enabled()
                    || client_adapters::is_codex_enabled();
                last_connector_check = std::time::Instant::now();
            }

            let raw_visual = {
                let state: tauri::State<'_, AppState> = app.state();
                let runtime = state.runtime_status();
                if runtime.running {
                    if cached_connector_enabled {
                        tray_runtime::TrayRuntimeVisual::Running
                    } else {
                        tray_runtime::TrayRuntimeVisual::Disconnected
                    }
                } else if runtime.starting {
                    tray_runtime::TrayRuntimeVisual::Booting
                } else if runtime.paused {
                    tray_runtime::TrayRuntimeVisual::Paused
                } else if runtime.installed && !runtime.proxy_reachable {
                    // Runtime should be up (installed, not paused, not booting)
                    // but the proxy isn't answering. Treat as unhealthy so the
                    // user has a visible signal the watchdog is working on it.
                    tray_runtime::TrayRuntimeVisual::Unhealthy
                } else {
                    tray_runtime::TrayRuntimeVisual::Off
                }
            };
            let visual = tray_runtime::debounced_tray_runtime_visual(
                raw_visual,
                last_non_booting,
                &mut unhealthy_streak,
            );

            if let Some(tray) = app.tray_by_id("headroom-tray") {
                let tooltip = match visual {
                    tray_runtime::TrayRuntimeVisual::Booting => "AI Switchboard — starting engine",
                    tray_runtime::TrayRuntimeVisual::Running => "AI Switchboard — engine active",
                    tray_runtime::TrayRuntimeVisual::Paused => {
                        "AI Switchboard — engine paused (Claude Code or Codex running normally)"
                    }
                    tray_runtime::TrayRuntimeVisual::Unhealthy => {
                        "AI Switchboard — engine unreachable, attempting restart"
                    }
                    tray_runtime::TrayRuntimeVisual::Disconnected => {
                        "AI Switchboard — Claude Code or Codex not connected"
                    }
                    tray_runtime::TrayRuntimeVisual::Off => "AI Switchboard — off",
                };

                let mut icon_changed = false;
                match visual {
                    tray_runtime::TrayRuntimeVisual::Booting => {
                        let icon =
                            icons.booting_frames[frame_index % icons.booting_frames.len()].clone();
                        let _ = tray.set_icon(Some(icon));
                        icon_changed = true;
                        frame_index = (frame_index + 1) % icons.booting_frames.len();
                        last_non_booting = Some(tray_runtime::TrayRuntimeVisual::Booting);
                    }
                    tray_runtime::TrayRuntimeVisual::Running => {
                        let dollars = {
                            let savings_state: tauri::State<'_, TraySessionSavings> = app.state();
                            let v = *savings_state.0.lock();
                            let d = v.floor() as u32;
                            #[cfg(debug_assertions)]
                            let d = d.max(1);
                            d
                        };
                        let changed_visual =
                            last_non_booting != Some(tray_runtime::TrayRuntimeVisual::Running);
                        let changed_dollars = last_displayed_dollars != Some(dollars);
                        if changed_visual || changed_dollars {
                            let (bw, bh) = icons.running_dims;
                            let (new_rgba, new_w, new_h) = tray_runtime::build_running_with_savings(
                                &icons.running_rgba,
                                bw,
                                bh,
                                dollars,
                            );
                            let _ = tray.set_icon(Some(tauri::image::Image::new_owned(
                                new_rgba, new_w, new_h,
                            )));
                            icon_changed = true;
                            last_non_booting = Some(tray_runtime::TrayRuntimeVisual::Running);
                            last_displayed_dollars = Some(dollars);
                        }
                    }
                    tray_runtime::TrayRuntimeVisual::Off => {
                        if last_non_booting != Some(tray_runtime::TrayRuntimeVisual::Off) {
                            let _ = tray.set_icon(Some(icons.off.clone()));
                            icon_changed = true;
                            last_non_booting = Some(tray_runtime::TrayRuntimeVisual::Off);
                        }
                    }
                    tray_runtime::TrayRuntimeVisual::Paused => {
                        if last_non_booting != Some(tray_runtime::TrayRuntimeVisual::Paused) {
                            let _ = tray.set_icon(Some(icons.paused.clone()));
                            icon_changed = true;
                            last_non_booting = Some(tray_runtime::TrayRuntimeVisual::Paused);
                            last_displayed_dollars = None;
                        }
                    }
                    tray_runtime::TrayRuntimeVisual::Unhealthy => {
                        if last_non_booting != Some(tray_runtime::TrayRuntimeVisual::Unhealthy) {
                            let _ = tray.set_icon(Some(icons.off.clone()));
                            icon_changed = true;
                            last_non_booting = Some(tray_runtime::TrayRuntimeVisual::Unhealthy);
                            last_displayed_dollars = None;
                        }
                    }
                    tray_runtime::TrayRuntimeVisual::Disconnected => {
                        if last_non_booting != Some(tray_runtime::TrayRuntimeVisual::Disconnected) {
                            let _ = tray.set_icon(Some(icons.off.clone()));
                            icon_changed = true;
                            // Only notify when transitioning from a healthy running
                            // state — not on first boot or from other non-running states.
                            if last_non_booting == Some(tray_runtime::TrayRuntimeVisual::Running) {
                                let _ = show_notification_impl(
                                    &app,
                                    "Headroom",
                                    "Claude Code or Codex is disconnected — open Headroom to re-enable.",
                                    Some("connectors".into()),
                                );
                            }
                            last_non_booting = Some(tray_runtime::TrayRuntimeVisual::Disconnected);
                            last_displayed_dollars = None;
                        }
                    }
                }

                // set_icon clobbers the tooltip on macOS, so re-apply whenever
                // we just swapped the icon — not only on tooltip text change.
                let tooltip_changed = last_tooltip.as_deref() != Some(tooltip);
                if icon_changed || tooltip_changed {
                    if let Err(err) = tray.set_tooltip(Some(tooltip)) {
                        log::warn!("tray: set_tooltip failed: {err}");
                    }
                    last_tooltip = Some(tooltip.to_string());
                }
            } else {
                break;
            }

            // Only transitional states need quick polling. In steady state the
            // tray icon is unchanged, and `runtime_status()` is one of the few
            // always-on paths that can still hit the local proxy / filesystem.
            let sleep = match visual {
                tray_runtime::TrayRuntimeVisual::Booting => std::time::Duration::from_millis(260),
                tray_runtime::TrayRuntimeVisual::Unhealthy => {
                    std::time::Duration::from_millis(1500)
                }
                _ => std::time::Duration::from_secs(5),
            };
            std::thread::sleep(sleep);
        }
    });
}

pub(crate) fn spawn_tray_savings_updater(app: AppHandle) {
    // The tray icon's dollar badge only redraws when the integer value
    // changes (see `changed_dollars` in `spawn_tray_runtime_icon_updater`),
    // so polling faster than the number ticks up is wasted work. 20s is
    // fast enough that the badge feels live during active traffic and slow
    // enough that `build_dashboard` runs ~3x/min instead of 12x/min.
    const INTERVAL: std::time::Duration = std::time::Duration::from_secs(20);
    std::thread::spawn(move || loop {
        std::thread::sleep(INTERVAL);
        let state: tauri::State<'_, AppState> = app.state();
        let dashboard = state.dashboard();
        let today_key = Local::now().format("%Y-%m-%d").to_string();
        let savings: f64 = dashboard
            .hourly_savings
            .iter()
            .filter(|p| p.hour.starts_with(&today_key))
            .map(|p| p.estimated_savings_usd)
            .sum();
        let savings_state: tauri::State<'_, TraySessionSavings> = app.state();
        *savings_state.0.lock() = savings;
        let _ = app.emit("savings-today-updated", savings);
    });
}

pub(crate) fn handle_window_event(window: &Window, event: &WindowEvent) {
    match event {
        WindowEvent::CloseRequested { api, .. } => {
            api.prevent_close();
            let _ = window.hide();
        }
        _ => {}
    }
}

pub(crate) struct TraySessionSavings(pub(crate) Mutex<f64>);

pub(crate) fn toggle_main_window(app: &AppHandle) -> tauri::Result<()> {
    if !onboarding_complete(app) {
        if let Some(window) = app.get_webview_window("main") {
            let _ = window.hide();
        }
        show_launcher_window(app)?;
        return Ok(());
    }

    hide_launcher_window(app)?;

    let Some(window) = app.get_webview_window("main") else {
        return Err(tauri::Error::WebviewNotFound);
    };

    if window.is_visible()? {
        window.hide()?;
    } else {
        show_main_window(app)?;
        // Start/verify headroom in the background so the window appears immediately.
        let app_bg = app.clone();
        std::thread::spawn(move || ensure_runtime_ready_for_tray(&app_bg));
    }

    Ok(())
}

pub(crate) fn ensure_runtime_ready_for_tray(app: &AppHandle) {
    let state: tauri::State<'_, AppState> = app.state();
    if state.runtime_is_paused() {
        return;
    }
    match state.ensure_headroom_running() {
        Ok(()) => port_conflict::note_proxy_started(app),
        Err(err) => {
            // Tray open is in-session (not a fresh launch); pass false so the
            // launch counter is preserved instead of double-counting clicks.
            let handled = port_conflict::note_proxy_failed(app, &err, false);
            if !handled {
                capture_headroom_start_failure("ensure_runtime_ready_for_tray failed", &err);
            }
        }
    }
}

pub(crate) fn onboarding_complete(app: &AppHandle) -> bool {
    let state: tauri::State<'_, AppState> = app.state();
    if !state.tool_manager.python_runtime_installed() {
        return false;
    }
    // Only require wizard completion on the very first launch. Existing users
    // (launch_count > 1) already went through setup before this flag existed.
    state.setup_wizard_complete() || state.launch_count() > 1
}

#[tauri::command]
pub(crate) fn complete_setup_wizard(state: tauri::State<'_, AppState>) {
    state.mark_setup_wizard_complete();
}

#[tauri::command]
pub(crate) async fn accept_terms(app: AppHandle, version: u32) {
    // Local acceptance is the authoritative gate (works offline / pre-signin).
    {
        let state: tauri::State<'_, AppState> = app.state();
        state.mark_terms_accepted(version);
    }
    // Best-effort: tell the server now. `fetch_grace_start` is blocking, so
    // run it off the IPC thread; failures are swallowed and the value rides
    // along on the next identity push regardless.
    std::thread::spawn(move || {
        let state: tauri::State<'_, AppState> = app.state();
        crate::pricing::push_terms_acceptance(&state, version);
    });
}

pub(crate) fn show_main_window(app: &AppHandle) -> tauri::Result<()> {
    let Some(window) = app.get_webview_window("main") else {
        return Err(tauri::Error::WebviewNotFound);
    };

    window.show()?;
    let _ = window.unminimize();
    window.set_focus()?;
    Ok(())
}

pub(crate) fn show_launcher_window(app: &AppHandle) -> tauri::Result<()> {
    let Some(window) = app.get_webview_window("launcher") else {
        return Err(tauri::Error::WebviewNotFound);
    };

    let _ = window.center();
    window.show()?;
    let _ = window.unminimize();
    let _ = window.center();
    window.set_focus()?;
    Ok(())
}

pub(crate) fn hide_launcher_window(app: &AppHandle) -> tauri::Result<()> {
    if let Some(window) = app.get_webview_window("launcher") {
        if window.is_visible()? {
            window.hide()?;
        }
    }
    Ok(())
}

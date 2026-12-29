//! Single source of truth for platform-aware product copy and capability flags.
//!
//! The desktop UI reads this once at boot (`get_platform_info`) instead of
//! hard-coding "AI Switchboard for Mac" in components, so Linux preview builds
//! present "AI Switchboard" while macOS keeps its platform-specific name.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlatformInfo {
    /// `std::env::consts::OS` value: `macos`, `linux`, `windows`, ...
    pub platform: String,
    /// Primary product name without platform suffix.
    pub app_name: String,
    /// Platform-aware display name used in user-facing copy.
    pub display_name: String,
    /// Support tier reported by the backend (`stable` / `experimental`).
    pub support_tier: String,
    /// True when the platform is a preview/experimental tier build.
    pub preview: bool,
    /// Convenience flag so the UI need not compare platform strings directly.
    pub is_mac: bool,
}

pub fn platform_info() -> PlatformInfo {
    let platform = std::env::consts::OS.to_string();
    let is_mac = cfg!(target_os = "macos");
    let support_tier = crate::state::current_platform_support_tier().to_string();
    let preview = support_tier != "stable";
    let display_name = if is_mac {
        "AI Switchboard for Mac".to_string()
    } else {
        "AI Switchboard".to_string()
    };
    PlatformInfo {
        platform,
        app_name: "AI Switchboard".to_string(),
        display_name,
        support_tier,
        preview,
        is_mac,
    }
}

#[tauri::command]
pub fn get_platform_info() -> PlatformInfo {
    platform_info()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn platform_info_derives_display_name_from_platform() {
        let info = platform_info();
        assert_eq!(info.platform, std::env::consts::OS);
        assert_eq!(info.app_name, "AI Switchboard");
        assert_eq!(info.is_mac, cfg!(target_os = "macos"));
        if cfg!(target_os = "macos") {
            assert_eq!(info.display_name, "AI Switchboard for Mac");
        } else {
            assert_eq!(info.display_name, "AI Switchboard");
        }
        assert_eq!(info.preview, info.support_tier != "stable");
    }

    #[test]
    fn platform_info_serializes_camel_case_without_secrets() {
        let json = serde_json::to_string(&platform_info()).expect("serialize platform info");
        for key in [
            "platform",
            "appName",
            "displayName",
            "supportTier",
            "preview",
            "isMac",
        ] {
            assert!(
                json.contains(&format!("\"{key}\"")),
                "missing {key}: {json}"
            );
        }
        assert!(
            !json.contains("key"),
            "platform info must not carry secrets"
        );
    }

    #[test]
    fn command_returns_the_same_shape_as_the_helper() {
        assert_eq!(get_platform_info(), platform_info());
    }
}

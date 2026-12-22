use std::path::PathBuf;

#[derive(Debug, serde::Deserialize, serde::Serialize)]
pub struct Config {
    #[serde(default)]
    pub download_dir: Option<PathBuf>,
    #[serde(default)]
    pub prompt_location: bool,
    #[serde(default = "default_update_interval")]
    pub update_check_interval_days: Option<u64>,
    #[serde(default)]
    pub end_game: Option<bool>,
    #[serde(default)]
    pub throttle_reprobe: Option<bool>,
    #[serde(default)]
    pub max_concurrent_downloads: Option<usize>,
    #[serde(default)]
    pub default_connections: Option<u16>,
    #[serde(default)]
    pub connect_timeout: Option<u64>,
    #[serde(default)]
    pub max_transfer_time: Option<u64>,
    #[serde(default)]
    pub retry_count: Option<u32>,
    #[serde(default)]
    pub retry_wait_ms: Option<u64>,
    #[serde(default)]
    pub default_proxy: Option<String>,
    #[serde(default)]
    pub default_rate_limit: Option<String>,
    #[serde(default)]
    pub bwlimit_schedule: Option<String>,
    #[serde(default)]
    pub auto_rename: Option<bool>,
    #[serde(default)]
    pub allow_overwrite: Option<bool>,
    #[serde(default)]
    pub content_disposition: Option<bool>,
    #[serde(default)]
    pub active_hours_from: Option<String>,
    #[serde(default)]
    pub active_hours_to: Option<String>,
    #[serde(default)]
    pub clipboard_monitor: bool,
    #[serde(default = "default_true")]
    pub download_categories: bool,
    #[serde(default)]
    pub post_download_action: Option<String>,
    /// Automatic-mode tuning. Nested so users can discover the controls
    /// as a group rather than scanning a flat list of `auto_*` keys.
    #[serde(default)]
    pub auto: AutoConfig,
    #[serde(default = "default_retry_after_max_seconds")]
    pub retry_after_max_seconds: u64,
    #[serde(default)]
    pub tui: TuiConfig,
}

#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
#[serde(default)]
pub struct TuiConfig {
    pub layout: String,
    pub auto_close: String,
    pub close_delay_seconds: u64,
}
impl Default for TuiConfig {
    fn default() -> Self {
        Self {
            layout: "classic".into(),
            auto_close: "on_success".into(),
            close_delay_seconds: 5,
        }
    }
}
impl TuiConfig {
    pub fn validate(&self) -> Result<(), String> {
        if !matches!(self.layout.as_str(), "classic" | "compact" | "inspector") {
            return Err("tui.layout must be classic, compact, or inspector".into());
        }
        if !matches!(self.auto_close.as_str(), "on_success" | "never") {
            return Err("tui.auto_close must be on_success or never".into());
        }
        if self.close_delay_seconds > 86400 {
            return Err("tui.close_delay_seconds must be at most 86400".into());
        }
        Ok(())
    }
}

#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
pub struct AutoConfig {
    /// Upper bound on connections when no explicit `-N` is given.
    #[serde(default = "default_max_auto_connections")]
    pub max_connections: usize,
    /// Files smaller than this in auto mode use a single connection.
    #[serde(default = "default_auto_small_mib")]
    pub single_connection_below_mib: u64,
    /// Under a rate limit the probe is meaningless; discard its estimate.
    #[serde(default = "default_true_bool")]
    pub discard_probe_when_rate_limited: bool,
}

impl Default for AutoConfig {
    fn default() -> Self {
        Self {
            max_connections: default_max_auto_connections(),
            single_connection_below_mib: default_auto_small_mib(),
            discard_probe_when_rate_limited: true,
        }
    }
}

fn default_max_auto_connections() -> usize {
    8
}
fn default_auto_small_mib() -> u64 {
    200
}
fn default_true_bool() -> bool {
    true
}
fn default_retry_after_max_seconds() -> u64 {
    300
}

impl Default for Config {
    fn default() -> Self {
        Self {
            download_dir: None,
            prompt_location: false,
            update_check_interval_days: default_update_interval(),
            end_game: None,
            throttle_reprobe: None,
            max_concurrent_downloads: None,
            default_connections: None,
            connect_timeout: None,
            max_transfer_time: None,
            retry_count: None,
            retry_wait_ms: None,
            default_proxy: None,
            default_rate_limit: None,
            bwlimit_schedule: None,
            auto_rename: None,
            allow_overwrite: None,
            content_disposition: None,
            active_hours_from: None,
            active_hours_to: None,
            clipboard_monitor: false,
            download_categories: true,
            post_download_action: None,
            auto: AutoConfig::default(),
            retry_after_max_seconds: default_retry_after_max_seconds(),
            tui: TuiConfig::default(),
        }
    }
}

fn default_update_interval() -> Option<u64> {
    Some(7)
}

fn default_true() -> bool {
    true
}

impl Config {
    pub fn load(path: Option<&std::path::Path>) -> Self {
        let config_path = path
            .map(|p| p.to_path_buf())
            .or_else(default_config_path)
            .unwrap_or_else(|| PathBuf::from("."));

        if !config_path.exists() {
            return Config::default();
        }

        match std::fs::read_to_string(&config_path) {
            Ok(content) => serde_json::from_str(&content).unwrap_or_else(|e| {
                tracing::warn!("Failed to parse config at {}: {e}", config_path.display());
                Config::default()
            }),
            Err(e) => {
                tracing::warn!("Failed to read config at {}: {e}", config_path.display());
                Config::default()
            }
        }
    }

    pub fn download_dir(&self) -> PathBuf {
        let raw = self
            .download_dir
            .clone()
            .or_else(dirs::download_dir)
            .unwrap_or_else(|| PathBuf::from("."));
        let raw_str = raw.to_string_lossy().to_string();
        let expanded = match shellexpand::full(&raw_str) {
            Ok(s) => s.to_string(),
            Err(_) => raw_str,
        };
        PathBuf::from(expanded)
    }

    pub fn save(&self) -> Result<(), Box<dyn std::error::Error>> {
        let path = default_config_path().ok_or("cannot determine config directory")?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let content = serde_json::to_string_pretty(self)?;
        std::fs::write(&path, content)?;
        Ok(())
    }
}

fn default_config_path() -> Option<PathBuf> {
    Some(zing_core::util::config_path())
}

#[cfg(test)]
mod preference_tests {
    use super::*;
    #[test]
    fn old_config_files_get_safe_presentation_defaults() {
        let c: Config = serde_json::from_str(r#"{"default_connections":4}"#).unwrap();
        assert_eq!(c.default_connections, Some(4));
        assert_eq!(c.tui.layout, "classic");
        assert_eq!(c.tui.auto_close, "on_success");
        assert_eq!(c.tui.close_delay_seconds, 5);
    }
    #[test]
    fn partial_tui_settings_preserve_other_defaults() {
        let c: Config = serde_json::from_str(r#"{"tui":{"layout":"inspector"}}"#).unwrap();
        assert_eq!(c.tui.layout, "inspector");
        assert_eq!(c.tui.close_delay_seconds, 5);
        assert!(c.tui.validate().is_ok());
    }
}

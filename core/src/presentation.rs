//! Safe, deliberately allow-listed information for interactive frontends.
//! Credentials, request bodies, header values, and hook commands never belong here.
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SettingSource {
    CommandLine,
    Configuration,
    Default,
    Daemon,
    Policy,
    #[default]
    Unknown,
}
impl SettingSource {
    pub fn label(&self) -> &'static str {
        match self {
            Self::CommandLine => "command line",
            Self::Configuration => "saved configuration",
            Self::Default => "default",
            Self::Daemon => "daemon task",
            Self::Policy => "UI policy",
            Self::Unknown => "not reported",
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Setting {
    pub key: String,
    pub label: String,
    pub value: String,
    pub source: SettingSource,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct TaskPresentation {
    pub settings: Vec<Setting>,
    pub verification: Option<String>,
}
impl TaskPresentation {
    pub fn add(&mut self, key: &str, label: &str, value: impl Into<String>, source: SettingSource) {
        self.settings.push(Setting {
            key: key.into(),
            label: label.into(),
            value: safe_text(&value.into()),
            source,
        });
    }
    pub fn value(&self, key: &str) -> Option<&str> {
        self.settings
            .iter()
            .find(|s| s.key == key)
            .map(|s| s.value.as_str())
    }
    /// A newly submitted task can retain its known origin. Existing daemon
    /// records report "daemon task" rather than guessing how they were created.
    pub fn preserve_sources(&mut self, previous: &Self) {
        for setting in &mut self.settings {
            if let Some(old) = previous.settings.iter().find(|old| {
                old.key == setting.key
                    && old.value == setting.value
                    && old.source != SettingSource::Unknown
            }) {
                setting.source = old.source.clone();
            }
        }
    }
}

pub fn host_only(value: &str) -> String {
    url::Url::parse(value)
        .ok()
        .and_then(|url| url.host_str().map(str::to_owned))
        .unwrap_or_else(|| "Configured".into())
}

/// Avoid treating user-controlled labels as terminal control sequences.
pub fn safe_text(value: &str) -> String {
    value.chars().filter(|c| !c.is_control()).collect()
}

/// Activity needs a host, not embedded credentials or signed URL parameters.
pub fn redact_urls(value: &str) -> String {
    let mut output = String::new();
    let mut rest = value;
    loop {
        let start = [rest.find("https://"), rest.find("http://")]
            .into_iter()
            .flatten()
            .min();
        let Some(start) = start else {
            output.push_str(rest);
            break;
        };
        output.push_str(&rest[..start]);
        let tail = &rest[start..];
        let end = tail
            .char_indices()
            .find(|(_, c)| c.is_whitespace() || matches!(c, '\"' | '\'' | '>' | ')'))
            .map_or(tail.len(), |(i, _)| i);
        let address = &tail[..end];
        if let Ok(url) = url::Url::parse(address) {
            output.push_str(&format!(
                "{}://{}/…",
                url.scheme(),
                url.host_str().unwrap_or("redacted")
            ));
        } else {
            output.push_str("[URL hidden]");
        }
        rest = &tail[end..];
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn presentation_redacts_url_credentials_parameters_and_control_sequences() {
        let line = redact_urls(
            "WARN: failed https://alice:secret@example.com/private?token=TOPSECRET#fragment next",
        );
        assert_eq!(line, "WARN: failed https://example.com/… next");
        assert_eq!(
            host_only("http://user:password@proxy.example.com:8080/?token=x"),
            "proxy.example.com"
        );
        assert!(!safe_text("file\x1b[31m\r\n").contains('\x1b'));
    }
    #[test]
    fn provenance_survives_refresh_only_when_the_resolved_value_matches() {
        let mut previous = TaskPresentation::default();
        previous.add("retry", "Retries", "7", SettingSource::CommandLine);
        let mut unchanged = TaskPresentation::default();
        unchanged.add("retry", "Retries", "7", SettingSource::Daemon);
        unchanged.preserve_sources(&previous);
        assert_eq!(unchanged.settings[0].source, SettingSource::CommandLine);
        unchanged.settings[0].value = "5".into();
        unchanged.settings[0].source = SettingSource::Daemon;
        unchanged.preserve_sources(&previous);
        assert_eq!(unchanged.settings[0].source, SettingSource::Daemon);
    }
}

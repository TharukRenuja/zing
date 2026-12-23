//! Resolve shared saved defaults once, before choosing the CLI/TUI or daemon path.
use crate::{
    args::{Args, Commands},
    config::Config,
};
use clap::{parser::ValueSource, ArgMatches};
use color_eyre::eyre::{eyre, Result};

struct Fields<'a> {
    connections: &'a mut Option<usize>,
    proxy: &'a mut Option<String>,
    rate: &'a mut u64,
    concurrent: &'a mut usize,
    retry: &'a mut u32,
    retry_wait: &'a mut u64,
    connect_timeout: &'a mut u64,
    max_time: &'a mut u64,
    end_game: &'a mut bool,
    no_end_game: &'a mut bool,
    reprobe: &'a mut bool,
    no_reprobe: &'a mut bool,
    content_disposition: &'a mut bool,
    no_content_disposition: &'a mut bool,
    rename: &'a mut bool,
    overwrite: &'a mut bool,
}

pub fn apply_config(args: &mut Args, matches: &ArgMatches, config: &Config) -> Result<()> {
    let (matches, fields) = match &mut args.command {
        None => (
            matches,
            Fields {
                connections: &mut args.connections,
                proxy: &mut args.proxy,
                rate: &mut args.max_download_rate,
                concurrent: &mut args.max_concurrent,
                retry: &mut args.retry,
                retry_wait: &mut args.retry_wait,
                connect_timeout: &mut args.connect_timeout,
                max_time: &mut args.max_time,
                end_game: &mut args.end_game,
                no_end_game: &mut args.no_end_game,
                reprobe: &mut args.throttle_reprobe,
                no_reprobe: &mut args.no_throttle_reprobe,
                content_disposition: &mut args.content_disposition,
                no_content_disposition: &mut args.no_content_disposition,
                rename: &mut args.auto_file_renaming,
                overwrite: &mut args.allow_overwrite,
            },
        ),
        Some(Commands::Tui {
            connections,
            proxy,
            max_download_rate,
            max_concurrent,
            retry,
            retry_wait,
            connect_timeout,
            max_time,
            end_game,
            no_end_game,
            throttle_reprobe,
            no_throttle_reprobe,
            content_disposition,
            no_content_disposition,
            auto_file_renaming,
            allow_overwrite,
            ..
        }) => (
            matches
                .subcommand_matches("tui")
                .expect("TUI command matches"),
            Fields {
                connections,
                proxy,
                rate: max_download_rate,
                concurrent: max_concurrent,
                retry,
                retry_wait,
                connect_timeout,
                max_time,
                end_game,
                no_end_game,
                reprobe: throttle_reprobe,
                no_reprobe: no_throttle_reprobe,
                content_disposition,
                no_content_disposition,
                rename: auto_file_renaming,
                overwrite: allow_overwrite,
            },
        ),
        _ => return Ok(()),
    };
    let explicit = |name: &str| matches.value_source(name) == Some(ValueSource::CommandLine);
    if !explicit("connections") {
        *fields.connections = config
            .default_connections
            .filter(|n| *n > 0)
            .map(usize::from);
    }
    if !explicit("proxy") {
        *fields.proxy = config.default_proxy.clone();
    }
    if !explicit("max_download_rate") {
        if let Some(rate) = &config.default_rate_limit {
            *fields.rate = crate::args::parse_bandwidth(rate)
                .map_err(|e| eyre!("Invalid default_rate_limit: {e}"))?;
        }
    }
    macro_rules! saved {
        ($flag:literal,$field:ident,$key:ident) => {
            if !explicit($flag) {
                if let Some(value) = config.$key {
                    *fields.$field = value;
                }
            }
        };
    }
    saved!("max_concurrent", concurrent, max_concurrent_downloads);
    saved!("retry", retry, retry_count);
    saved!("retry_wait", retry_wait, retry_wait_ms);
    saved!("connect_timeout", connect_timeout, connect_timeout);
    saved!("max_time", max_time, max_transfer_time);
    resolve_bool(fields.end_game, fields.no_end_game, config.end_game, true);
    resolve_bool(
        fields.reprobe,
        fields.no_reprobe,
        config.throttle_reprobe,
        true,
    );
    resolve_bool(
        fields.content_disposition,
        fields.no_content_disposition,
        config.content_disposition,
        true,
    );
    // An explicit file-safety choice wins over a different saved policy.
    if explicit("auto_file_renaming") {
        *fields.overwrite = false;
    } else if explicit("allow_overwrite") {
        *fields.rename = false;
    } else {
        *fields.rename = config.auto_rename.unwrap_or(*fields.rename);
        *fields.overwrite = config.allow_overwrite.unwrap_or(*fields.overwrite);
    }
    Ok(())
}

fn resolve_bool(yes: &mut bool, no: &mut bool, saved: Option<bool>, default: bool) {
    if !*yes && !*no {
        let value = saved.unwrap_or(default);
        *yes = value;
        *no = !value;
    }
}

/// Resolve client-relative file paths before handing them to another process.
pub fn daemon_path(path: Option<&str>) -> std::io::Result<Option<std::path::PathBuf>> {
    path.map(std::path::absolute).transpose()
}

pub async fn expand_input(mut urls: Vec<String>, path: Option<&str>) -> Result<Vec<String>> {
    if let Some(path) = path {
        let content = tokio::fs::read_to_string(path)
            .await
            .map_err(|error| eyre!("Cannot read input file '{path}': {error}"))?;
        for line in content.lines().map(str::trim) {
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let value = line.split_once(" #").map_or(line, |(url, _)| url).trim();
            urls.push(value.to_owned());
        }
        if urls.is_empty() {
            return Err(eyre!("Input file '{path}' contains no URLs"));
        }
    }
    for value in &urls {
        let parsed =
            url::Url::parse(value).map_err(|_| eyre!("Invalid download URL in batch input"))?;
        if !matches!(parsed.scheme(), "http" | "https") || !parsed.has_host() {
            return Err(eyre!("Batch downloads require HTTP(S) URLs"));
        }
    }
    Ok(urls)
}

pub fn tui_presentation(
    args: &Args,
    matches: &ArgMatches,
    config: &Config,
) -> zing_core::presentation::TaskPresentation {
    use zing_core::human::{binary_bytes, binary_speed};
    use zing_core::presentation::{SettingSource as Source, TaskPresentation};
    let Some(Commands::Tui {
        connections,
        max_download_rate,
        max_concurrent,
        max_filesize,
        retry,
        retry_wait,
        connect_timeout,
        max_time,
        proxy,
        mirror,
        header,
        user,
        digest,
        load_cookies,
        save_cookies,
        insecure,
        allow_overwrite,
        auto_file_renaming,
        content_disposition,
        no_content_disposition,
        end_game,
        no_end_game,
        throttle_reprobe,
        no_throttle_reprobe,
        user_agent,
        ..
    }) = &args.command
    else {
        return TaskPresentation::default();
    };
    let m = matches.subcommand_matches("tui").unwrap();
    let source = |key: &str| {
        let opposite = match key {
            "end_game" => Some("no_end_game"),
            "throttle_reprobe" => Some("no_throttle_reprobe"),
            "content_disposition" => Some("no_content_disposition"),
            _ => None,
        };
        let derived = match key {
            "user" => {
                *digest
                    || user.is_some()
                    || header.iter().any(|h| {
                        h.split_once(':')
                            .is_some_and(|(k, _)| k.eq_ignore_ascii_case("authorization"))
                    })
            }
            "load_cookies" => header.iter().any(|h| {
                h.split_once(':')
                    .is_some_and(|(k, _)| k.eq_ignore_ascii_case("cookie"))
            }),
            "header" => user.is_some() && !*digest,
            _ => false,
        };
        if derived {
            return Source::CommandLine;
        }
        if m.value_source(key) == Some(ValueSource::CommandLine)
            || opposite.is_some_and(|key| m.value_source(key) == Some(ValueSource::CommandLine))
        {
            return Source::CommandLine;
        }
        let saved = match key {
            "connections" => config.default_connections.is_some(),
            "proxy" => config.default_proxy.is_some(),
            "max_download_rate" => config.default_rate_limit.is_some(),
            "max_concurrent" => config.max_concurrent_downloads.is_some(),
            "retry" => config.retry_count.is_some(),
            "retry_wait" => config.retry_wait_ms.is_some(),
            "connect_timeout" => config.connect_timeout.is_some(),
            "max_time" => config.max_transfer_time.is_some(),
            "end_game" => config.end_game.is_some(),
            "throttle_reprobe" => config.throttle_reprobe.is_some(),
            "content_disposition" => config.content_disposition.is_some(),
            _ => false,
        };
        if saved {
            Source::Configuration
        } else {
            Source::Default
        }
    };
    let mut p = TaskPresentation::default();
    let mut add = |key, label, value| p.add(key, label, value, source(key));
    add(
        "connections",
        "Connections",
        connections
            .map(|n| format!("Fixed limit {n}"))
            .unwrap_or_else(|| "Adaptive".into()),
    );
    add(
        "max_download_rate",
        "Speed limit",
        if *max_download_rate == 0 {
            "Unlimited".into()
        } else {
            binary_speed(*max_download_rate)
        },
    );
    add(
        "max_concurrent",
        "Simultaneous downloads",
        if *max_concurrent == 0 {
            "Unlimited".into()
        } else {
            max_concurrent.to_string()
        },
    );
    add("retry", "Retries", retry.to_string());
    add("retry_wait", "Retry wait", format!("{retry_wait} ms"));
    add(
        "connect_timeout",
        "Connect timeout",
        format!("{connect_timeout} s"),
    );
    add("max_time", "Transfer timeout", format!("{max_time} s"));
    add(
        "content_disposition",
        "Server filename",
        if *content_disposition || !*no_content_disposition {
            "Enabled"
        } else {
            "Disabled"
        }
        .into(),
    );
    add(
        "proxy",
        "Proxy",
        proxy
            .as_deref()
            .map(zing_core::presentation::host_only)
            .unwrap_or_else(|| "None".into()),
    );
    add("mirror", "Mirrors", mirror.len().to_string());
    add(
        "header",
        "Request headers",
        (header.len() + usize::from(user.is_some() && !*digest)).to_string(),
    );
    add(
        "user",
        "Authentication",
        if *digest {
            "Digest configured"
        } else if user.is_some()
            || header.iter().any(|h| {
                h.split_once(':')
                    .is_some_and(|(k, _)| k.eq_ignore_ascii_case("authorization"))
            })
        {
            "Configured"
        } else {
            "None"
        }
        .into(),
    );
    add(
        "load_cookies",
        "Cookie input",
        if load_cookies.is_some() {
            "File configured"
        } else if header.iter().any(|h| {
            h.split_once(':')
                .is_some_and(|(k, _)| k.eq_ignore_ascii_case("cookie"))
        }) {
            "Header configured"
        } else {
            "None"
        }
        .into(),
    );
    add(
        "save_cookies",
        "Cookie output",
        if save_cookies.is_some() {
            "File configured"
        } else {
            "None"
        }
        .into(),
    );
    add(
        "insecure",
        "TLS verification",
        if *insecure { "Disabled" } else { "Enabled" }.into(),
    );
    add(
        "user_agent",
        "User-Agent",
        if user_agent.is_some() {
            "Custom"
        } else {
            "Default"
        }
        .into(),
    );
    add(
        "max_filesize",
        "Size limit",
        if *max_filesize == 0 {
            "Unlimited".into()
        } else {
            binary_bytes(*max_filesize)
        },
    );
    add(
        "end_game",
        "End-game",
        if *end_game || !*no_end_game {
            "Enabled"
        } else {
            "Disabled"
        }
        .into(),
    );
    add(
        "throttle_reprobe",
        "Speed re-probe",
        if *throttle_reprobe || !*no_throttle_reprobe {
            "Enabled"
        } else {
            "Disabled"
        }
        .into(),
    );
    let conflict_source = if m.value_source("allow_overwrite") == Some(ValueSource::CommandLine)
        || m.value_source("auto_file_renaming") == Some(ValueSource::CommandLine)
    {
        Source::CommandLine
    } else if *allow_overwrite && config.allow_overwrite == Some(true)
        || *auto_file_renaming && config.auto_rename == Some(true)
    {
        Source::Configuration
    } else {
        Source::Policy
    };
    p.add(
        "file_conflicts",
        "File conflicts",
        if *allow_overwrite {
            "Overwrite"
        } else {
            "Rename"
        },
        conflict_source,
    );
    p
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::{CommandFactory, FromArgMatches};
    fn resolved(tui: bool, flags: &[&str], config: &Config) -> Args {
        let mut argv = vec!["zing"];
        if tui {
            argv.push("tui");
        }
        argv.extend(flags);
        argv.push("https://example.com/file");
        let matches = Args::command().try_get_matches_from(argv).unwrap();
        let mut args = Args::from_arg_matches(&matches).unwrap();
        apply_config(&mut args, &matches, config).unwrap();
        args
    }
    type ResolvedValues = (
        Option<usize>,
        u64,
        usize,
        u32,
        u64,
        u64,
        bool,
        bool,
        Option<String>,
        bool,
    );
    fn values(args: &Args) -> ResolvedValues {
        match &args.command {
            Some(Commands::Tui {
                connections,
                max_download_rate,
                max_concurrent,
                retry,
                connect_timeout,
                max_time,
                end_game,
                throttle_reprobe,
                proxy,
                allow_overwrite,
                ..
            }) => (
                *connections,
                *max_download_rate,
                *max_concurrent,
                *retry,
                *connect_timeout,
                *max_time,
                *end_game,
                *throttle_reprobe,
                proxy.clone(),
                *allow_overwrite,
            ),
            _ => (
                args.connections,
                args.max_download_rate,
                args.max_concurrent,
                args.retry,
                args.connect_timeout,
                args.max_time,
                args.end_game,
                args.throttle_reprobe,
                args.proxy.clone(),
                args.allow_overwrite,
            ),
        }
    }
    #[test]
    fn cli_and_tui_share_saved_defaults() {
        let config = Config {
            default_connections: Some(4),
            default_rate_limit: Some("2MB".into()),
            max_concurrent_downloads: Some(2),
            retry_count: Some(9),
            connect_timeout: Some(11),
            max_transfer_time: Some(50),
            end_game: Some(false),
            throttle_reprobe: Some(false),
            default_proxy: Some("http://localhost:8080".into()),
            allow_overwrite: Some(true),
            ..Default::default()
        };
        let plain = values(&resolved(false, &[], &config));
        let tui = values(&resolved(true, &[], &config));
        assert_eq!(plain, tui);
        assert_eq!(
            plain,
            (
                Some(4),
                2 * 1024 * 1024,
                2,
                9,
                11,
                50,
                false,
                false,
                Some("http://localhost:8080".into()),
                true
            )
        );
    }
    #[test]
    fn explicit_default_values_and_zero_override_saved_values() {
        let config = Config {
            default_connections: Some(8),
            default_rate_limit: Some("2MB".into()),
            max_concurrent_downloads: Some(9),
            retry_count: Some(9),
            connect_timeout: Some(11),
            ..Default::default()
        };
        for tui in [false, true] {
            let args = resolved(
                tui,
                &[
                    "-N",
                    "1",
                    "-r",
                    "0",
                    "--max-concurrent",
                    "0",
                    "--retry",
                    "5",
                    "--connect-timeout",
                    "30",
                ],
                &config,
            );
            let v = values(&args);
            assert_eq!((v.0, v.1, v.2, v.3, v.4), (Some(1), 0, 0, 5, 30));
        }
    }
    #[test]
    fn explicit_negative_flags_override_enabled_defaults() {
        for tui in [false, true] {
            let args = resolved(
                tui,
                &["--no-end-game", "--no-throttle-reprobe"],
                &Config::default(),
            );
            let v = values(&args);
            assert!(!v.6 && !v.7);
        }
    }
    #[test]
    fn explicit_rename_does_not_inherit_saved_overwrite() {
        for tui in [false, true] {
            assert!(
                !values(&resolved(
                    tui,
                    &["--auto-file-renaming"],
                    &Config {
                        allow_overwrite: Some(true),
                        ..Default::default()
                    }
                ))
                .9
            );
        }
    }
}

#[cfg(test)]
mod presentation_tests {
    use super::*;
    use clap::{CommandFactory, FromArgMatches};
    use zing_core::presentation::SettingSource;
    #[test]
    fn settings_explain_overrides_and_never_copy_credentials_or_header_values() {
        let matches = Args::command()
            .try_get_matches_from([
                "zing",
                "tui",
                "-F",
                "batch.txt",
                "-N",
                "8",
                "-r",
                "500KB",
                "-u",
                "alice:TOPSECRET",
                "-H",
                "Authorization: Bearer HEADERSECRET",
                "-H",
                "Cookie: token=COOKIESECRET",
                "-x",
                "http://proxyuser:PROXYSECRET@proxy.example.com:8080",
                "https://example.com/file",
            ])
            .unwrap();
        let mut args = Args::from_arg_matches(&matches).unwrap();
        let config = Config {
            retry_count: Some(7),
            default_connections: Some(4),
            ..Default::default()
        };
        apply_config(&mut args, &matches, &config).unwrap();
        let details = tui_presentation(&args, &matches, &config);
        let find = |key| details.settings.iter().find(|s| s.key == key).unwrap();
        assert_eq!(find("connections").value, "Fixed limit 8");
        assert_eq!(find("connections").source, SettingSource::CommandLine);
        assert_eq!(find("retry").source, SettingSource::Configuration);
        assert_eq!(find("retry").value, "7");
        assert_eq!(find("max_time").source, SettingSource::Default);
        assert_eq!(find("file_conflicts").source, SettingSource::Policy);
        assert_eq!(find("proxy").value, "proxy.example.com");
        let text = serde_json::to_string(&details).unwrap();
        for secret in [
            "TOPSECRET",
            "HEADERSECRET",
            "COOKIESECRET",
            "PROXYSECRET",
            "proxyuser",
        ] {
            assert!(!text.contains(secret));
        }
    }
    #[tokio::test]
    async fn input_files_share_order_comments_validation_and_fragments() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("batch.txt");
        std::fs::write(
            &path,
            "# downloads\n\nhttps://example.com/one#fragment\n https://example.com/two # comment\n",
        )
        .unwrap();
        let urls = expand_input(vec!["https://example.com/first".into()], path.to_str())
            .await
            .unwrap();
        assert_eq!(
            urls,
            [
                "https://example.com/first",
                "https://example.com/one#fragment",
                "https://example.com/two"
            ]
        );
        std::fs::write(&path, "# nothing\n").unwrap();
        assert!(expand_input(vec![], path.to_str()).await.is_err());
        std::fs::write(&path, "not a URL\n").unwrap();
        assert!(expand_input(vec![], path.to_str()).await.is_err());
    }
}

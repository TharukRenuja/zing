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

//! Progressive help, generated from the same clap arguments used for parsing.
use crate::args::Args;
use clap::CommandFactory;

pub const TOPICS: [&str; 10] = [
    "overview",
    "download",
    "http",
    "auth",
    "connection",
    "tls",
    "output",
    "advanced",
    "all",
    "topics",
];
const COMMON: &[&str] = &[
    "output",
    "dir",
    "connections",
    "max_download_rate",
    "max_concurrent",
    "input_file",
    "quiet",
    "standalone",
    "help",
    "version",
];
const GROUPS: &[(&str, &str, &[&str])] = &[
    (
        "download",
        "DOWNLOAD OPTIONS",
        &[
            "output",
            "dir",
            "connections",
            "max_download_rate",
            "max_concurrent",
            "max_filesize",
            "checksum",
            "mirror",
            "metalink",
            "input_file",
            "auto_file_renaming",
            "allow_overwrite",
            "content_disposition",
            "no_content_disposition",
            "standalone",
            "dry_run",
        ],
    ),
    (
        "http",
        "HTTP REQUEST OPTIONS",
        &[
            "referer",
            "header",
            "include",
            "method",
            "data",
            "get",
            "head",
            "upload_file",
            "content_type",
            "pipe",
            "user_agent",
            "cookie",
        ],
    ),
    (
        "auth",
        "AUTHENTICATION",
        &[
            "user",
            "cookie",
            "load_cookies",
            "save_cookies",
            "netrc",
            "digest",
        ],
    ),
    (
        "connection",
        "CONNECTION AND RETRY OPTIONS",
        &[
            "proxy",
            "retry",
            "retry_wait",
            "connect_timeout",
            "max_time",
            "low_speed_limit",
            "low_speed_time",
        ],
    ),
    ("tls", "TLS OPTIONS", &["insecure", "cert", "cert_key"]),
    (
        "output",
        "OUTPUT AND DIAGNOSTICS",
        &["quiet", "progress", "write_out", "verbose", "log"],
    ),
    (
        "advanced",
        "ADVANCED OPTIONS",
        &[
            "bwlimit",
            "save_interval",
            "end_game",
            "no_end_game",
            "throttle_reprobe",
            "no_throttle_reprobe",
            "on_download_complete",
            "on_download_error",
        ],
    ),
];

/// Clap disables generated help recursively when root help is customized.
/// Restore the normal help action on every generated subcommand.
pub fn command() -> clap::Command {
    fn subcommand(command: clap::Command) -> clap::Command {
        command
            .arg(
                clap::Arg::new("help")
                    .short('h')
                    .long("help")
                    .action(clap::ArgAction::Help)
                    .help("Show help"),
            )
            .mut_args(|arg| {
                let heading = GROUPS
                    .iter()
                    .find(|(_, _, ids)| ids.contains(&arg.get_id().as_str()))
                    .map(|(_, heading, _)| *heading);
                if let Some(heading) = heading {
                    arg.help_heading(heading)
                } else if matches!(arg.get_id().as_str(), "layout" | "keep_open") {
                    arg.help_heading("INTERFACE OPTIONS")
                } else {
                    arg
                }
            })
            .mut_subcommands(subcommand)
    }
    Args::command().mut_subcommands(subcommand)
}

fn options(ids: &[&str], heading: &'static str, overview: bool) -> String {
    let mut base = command();
    base.build();
    let mut command = base
        .mut_args(|arg| {
            let visible = ids.contains(&arg.get_id().as_str());
            let values = arg.get_action().takes_values();
            let arg = arg.hide(!visible).help_heading(heading);
            if values {
                arg.hide_default_value(overview)
            } else {
                arg
            }
        })
        .mut_subcommands(|subcommand| subcommand.hide(true))
        .help_template("{all-args}")
        .term_width(crate::progress::terminal_width().clamp(60, 100));
    command.render_help().to_string()
}

pub fn render(topic: &str) -> String {
    let command = Args::command();
    let mut description = command.clone().help_template("{about}").term_width(
        crate::progress::terminal_width()
            .clamp(60, 100)
            .saturating_sub(2),
    );
    let about = description.render_help().to_string();
    let mut text = format!("DESCRIPTION\n  {}\n\n", about.trim().replace('\n', "\n  "));
    if topic == "overview" {
        text.push_str("USAGE\n  zing [options] <URL>...\n  zing <command>\n\nARGUMENTS\n  URL  One or more URLs to download\n\n");
        text.push_str(&options(COMMON, "COMMON OPTIONS", true));
        text.push_str("\nCOMMANDS\n");
        for name in [
            "tui",
            "task",
            "schedule",
            "daemon",
            "config",
            "extension",
            "update",
        ] {
            let subcommand = command.find_subcommand(name).expect("documented command");
            text.push_str(&format!(
                "  {:<12}{}\n",
                subcommand.get_name(),
                subcommand
                    .get_about()
                    .map(|s| s.to_string())
                    .unwrap_or_default()
            ));
        }
        text.push_str("\nEXAMPLES\n  zing https://example.com/file.zip\n  zing -W downloads https://example.com/file.zip\n  zing tui URL1 URL2\n  zing task list\n\n");
        text.push_str("Plain URLs save to disk. HTTP method/body flags print the response unless -o or -W\nselects a file destination.\nA compatible running daemon is used automatically; --standalone downloads in this process.\n\nMORE HELP\n  zing --help <topic>    Show options for one topic\n  zing --help all        Show every option, grouped by topic\n  zing task --help       Show task commands\n\nTopics: download, http, auth, connection, tls, output, advanced\n");
    } else if topic == "topics" {
        text.push_str("HELP TOPICS\n");
        for (name, heading, _) in GROUPS {
            text.push_str(&format!("  {name:<12}{heading}\n"));
        }
        text.push_str(
            "  all         Every option\n\nUse zing --help <topic> or zing <command> --help.\n",
        );
    } else {
        // A flag may be discoverable under multiple topics; list it once in all.
        let mut seen = std::collections::HashSet::new();
        for (name, heading, ids) in GROUPS {
            if topic == "all" || topic == *name {
                let ids = ids
                    .iter()
                    .copied()
                    .filter(|id| seen.insert(*id))
                    .collect::<Vec<_>>();
                text.push_str(&options(&ids, heading, false));
                text.push('\n');
            }
        }
        if topic == "all" {
            text.push_str(&options(&["help", "version"], "HELP AND VERSION", false));
            text.push('\n');
        }
        text.push_str("Defaults shown are built-in values. Explicit flags override saved configuration, which overrides built-in defaults.\nUse zing --help topics to browse topics, or zing <command> --help for command help.\n");
        if topic == "http" {
            text.push_str("\nPlain URLs download to disk. Method/body flags print the response unless -o or -W selects a file destination.\nExamples:\n  zing -I https://example.com\n  zing -X POST -d 'name=zing' https://example.com\n");
        }
    }
    use std::io::IsTerminal;
    if std::io::stdout().is_terminal()
        && std::env::var_os("NO_COLOR").is_none()
        && std::env::var("TERM").as_deref() != Ok("dumb")
    {
        text = text
            .split_inclusive('\n')
            .map(|line| {
                let heading = line.trim_end_matches('\n');
                if !heading.is_empty()
                    && heading.chars().any(|c| c.is_ascii_uppercase())
                    && heading
                        .chars()
                        .all(|c| c.is_ascii_uppercase() || matches!(c, ' ' | ':'))
                {
                    format!(
                        "\x1b[1m{heading}\x1b[0m{}",
                        if line.ends_with('\n') { "\n" } else { "" }
                    )
                } else {
                    line.to_owned()
                }
            })
            .collect();
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_root_option_is_discoverable_in_full_help() {
        let mut command = Args::command();
        command.build();
        let all = render("all");
        for arg in command.get_arguments() {
            if let Some(long) = arg.get_long() {
                assert!(
                    all.contains(&format!("--{long}")),
                    "Missing {}",
                    arg.get_id()
                );
            }
        }
    }
    #[test]
    fn overview_is_short_and_advanced_options_remain_in_topics() {
        let overview = render("overview");
        assert!(overview.contains("<URL>..."));
        assert!(overview.contains("task"));
        assert!(!overview.contains("--cert-key"));
        assert!(!overview.contains("--on-download-complete"));
        assert!(render("tls").contains("--cert-key"));
        assert!(render("advanced").contains("--on-download-complete"));
        assert!(overview.lines().count() < 65);
    }
}

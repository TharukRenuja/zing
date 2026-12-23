use clap::{Parser, Subcommand, ValueEnum};
use std::path::PathBuf;

#[derive(Copy, Clone, Debug, PartialEq, ValueEnum)]
pub enum ProgressType {
    Bar,
    Json,
    None,
}

pub(crate) fn parse_bandwidth(s: &str) -> Result<u64, String> {
    if s.trim() == "0" {
        return Ok(0);
    }
    zing_core::bandwidth::parse_rate(s).ok_or_else(|| format!("invalid bandwidth value: '{s}'"))
}

#[derive(Parser, Debug)]
#[command(name = "zing", version, about = "A modern HTTP download manager and client with segmented concurrent downloads, adaptive connections, and intelligent server probing.", long_about = None, disable_help_subcommand = true, disable_help_flag = true)]
pub struct Args {
    #[arg(skip)]
    pub tui_presentation: zing_core::presentation::TaskPresentation,
    #[command(subcommand)]
    pub command: Option<Commands>,

    #[arg(value_name = "URL", help = "URLs to download")]
    pub urls: Vec<String>,

    #[arg(short='h', long="help", num_args=0..=1, default_missing_value="overview", value_name="TOPIC", value_parser=crate::help::TOPICS, hide_possible_values=true, help="Show help, a topic, or all options")]
    pub help: Option<String>,

    #[arg(long = "output", short = 'o', help = "Output filename")]
    #[arg(value_name = "FILE")]
    pub output: Option<PathBuf>,

    #[arg(
        long = "output-dir",
        visible_alias = "dir",
        short = 'W',
        help = "Directory to save files in"
    )]
    #[arg(value_name = "DIR")]
    pub dir: Option<PathBuf>,

    #[arg(
        long = "connections",
        short = 'N',
        help = "Parallel connections (default: adaptive)"
    )]
    #[arg(value_name = "COUNT")]
    pub connections: Option<usize>,

    #[arg(
        long = "quiet",
        short = 'q',
        help = "Quiet mode (suppress all progress output)"
    )]
    pub quiet: bool,

    #[arg(
        long = "progress",
        value_enum,
        default_value = "bar",
        help = "Progress output format"
    )]
    pub progress: ProgressType,

    #[arg(long = "insecure", short = 'k', help = "Skip TLS verification")]
    pub insecure: bool,

    #[arg(
        long = "max-download-rate",
        short = 'r',
        value_parser = parse_bandwidth,
        default_value = "0",
        help = "Limit download speed (e.g. 2MB; 0 = unlimited)"
    )]
    #[arg(value_name = "RATE")]
    pub max_download_rate: u64,

    #[arg(
        long = "max-concurrent",
        default_value = "3",
        help = "Max concurrent downloads (0 = unlimited)"
    )]
    #[arg(value_name = "COUNT")]
    pub max_concurrent: usize,

    #[arg(
        long = "max-filesize",
        short = 'S',
        value_parser = parse_bandwidth,
        default_value = "0",
        help = "Max file size (500KB, 2MB, 1GB, 0 = unlimited). Skips download if Content-Length exceeds this."
    )]
    #[arg(value_name = "SIZE")]
    pub max_filesize: u64,

    #[arg(
        long = "checksum",
        short = 'c',
        help = "Verify checksum (auto-detect type by length)"
    )]
    #[arg(value_name = "HASH")]
    pub checksum: Option<String>,

    #[arg(long = "proxy", short = 'x', help = "HTTP/HTTPS proxy")]
    #[arg(value_name = "URL")]
    pub proxy: Option<String>,

    #[arg(long = "mirror", short = 'm', help = "Mirror URLs for failover")]
    #[arg(value_name = "URL")]
    pub mirror: Vec<String>,

    #[arg(
        long = "bwlimit",
        short = 'b',
        help = "Bandwidth schedule (e.g. '08:00,500KB 18:00,2MB')"
    )]
    #[arg(value_name = "SCHEDULE")]
    pub bwlimit: Option<String>,

    #[arg(
        long = "referer",
        short = 'R',
        help = "Referer URL (sets the Referer header)"
    )]
    pub referer: Option<String>,

    #[arg(
        long = "user",
        short = 'u',
        help = "HTTP basic auth username:password (e.g. 'user:pass' or 'token')"
    )]
    pub user: Option<String>,

    #[arg(
        long = "header",
        short = 'H',
        help = "Custom HTTP header (e.g. 'User-Agent: MyApp/1.0'). Can be repeated."
    )]
    pub header: Vec<String>,

    #[arg(
        long = "metalink",
        short = 'M',
        help = "Metalink (.meta4) file — extracts mirrors, checksums, and filename"
    )]
    #[arg(value_name = "FILE")]
    pub metalink: Option<String>,

    #[arg(
        long = "retry",
        default_value = "5",
        help = "Max retry attempts per connection"
    )]
    #[arg(value_name = "COUNT")]
    pub retry: u32,

    #[arg(
        long = "retry-wait",
        default_value = "500",
        help = "Base retry wait in milliseconds (doubles each attempt)"
    )]
    #[arg(value_name = "MS")]
    pub retry_wait: u64,

    #[arg(
        long = "connect-timeout",
        default_value = "30",
        help = "Connection timeout in seconds"
    )]
    #[arg(value_name = "SECONDS")]
    pub connect_timeout: u64,

    #[arg(
        long = "max-time",
        default_value = "300",
        help = "Maximum total transfer time in seconds"
    )]
    #[arg(value_name = "SECONDS")]
    pub max_time: u64,

    #[arg(
        long = "low-speed-limit",
        default_value = "0",
        help = "Low speed limit in bytes/sec (abort if below this, 0 = disabled)"
    )]
    #[arg(value_name = "BYTES/SEC")]
    pub low_speed_limit: u64,

    #[arg(
        long = "low-speed-time",
        default_value = "30",
        help = "Time in seconds to wait before aborting a slow connection"
    )]
    #[arg(value_name = "SECONDS")]
    pub low_speed_time: u64,

    #[arg(
        long = "save-interval",
        default_value = "5",
        help = "Control file save interval in seconds"
    )]
    #[arg(value_name = "SECONDS")]
    pub save_interval: u64,

    #[arg(
        long = "input-file",
        short = 'F',
        help = "Read URLs from file (one per line, # for comments)"
    )]
    #[arg(value_name = "FILE")]
    pub input_file: Option<String>,

    #[arg(
        long = "include",
        short = 'i',
        help = "Print the response status line and headers before the body (request mode)"
    )]
    pub include: bool,

    #[arg(
        long = "write-out",
        short = 'w',
        value_name = "FORMAT",
        help = "Print a summary after the transfer. Variables: %{http_code}, %{size_download}, \
                %{time_total}, %{speed_download}, %{url_effective}, %{filename_effective}, \
                %{num_connections}"
    )]
    pub write_out: Option<String>,

    #[arg(
        long = "cookie",
        value_name = "NAME=VALUE",
        help = "Send a cookie with the request, repeatable. Merged with any -H 'Cookie:' header."
    )]
    pub cookie: Vec<String>,

    #[arg(
        long = "verbose",
        short = 'v',
        action = clap::ArgAction::Count,
        help = "Log more detail. -v for debug, -vv for trace"
    )]
    pub verbose: u8,

    #[arg(
        long = "method",
        short = 'X',
        help = "HTTP method (GET, HEAD, POST, PUT, PATCH, DELETE, QUERY, ...) — any RFC 9110 token"
    )]
    pub method: Option<String>,

    #[arg(
        long = "data",
        short = 'd',
        value_name = "DATA",
        action = clap::ArgAction::Append,
        help = "Request body sent inline; repeat or use @path to read a file. Implies POST"
    )]
    pub data: Vec<String>,

    #[arg(
        long = "get",
        short = 'G',
        help = "Move --data into the query string and use GET"
    )]
    pub get: bool,

    #[arg(
        long = "head",
        short = 'I',
        help = "Show document info only (HEAD request)"
    )]
    pub head: bool,

    #[arg(
        long = "upload-file",
        short = 'T',
        help = "Send FILE as the request body (PUT/POST)"
    )]
    #[arg(value_name = "FILE")]
    pub upload_file: Option<String>,

    #[arg(
        long = "content-type",
        value_name = "TYPE",
        help = "Content-Type for the request body [default: application/x-www-form-urlencoded for --data, none sent for -T]"
    )]
    pub content_type: Option<String>,

    #[arg(
        long = "pipe",
        short = 'p',
        default_missing_value = "raw",
        num_args = 0..=1,
        require_equals = true,
        help = "Pipe output mode: 'raw' (default, no value), 'sh', 'run', 'bash', 'python', 'node', 'tar', 'app', 'install'"
    )]
    #[arg(value_name = "MODE")]
    pub pipe: Option<String>,

    #[arg(long = "user-agent", short = 'A', help = "Custom User-Agent header")]
    #[arg(value_name = "TEXT")]
    pub user_agent: Option<String>,

    #[arg(
        long = "dry-run",
        help = "Show what would be downloaded without fetching content"
    )]
    pub dry_run: bool,

    #[arg(
        long = "standalone",
        help = "Force standalone mode even if the daemon is running"
    )]
    pub standalone: bool,

    #[arg(
        long = "auto-file-renaming",
        help = "Auto-rename file if exists (e.g. file-1.ext)"
    )]
    pub auto_file_renaming: bool,

    #[arg(
        long = "allow-overwrite",
        help = "Overwrite existing files without prompting"
    )]
    pub allow_overwrite: bool,

    #[arg(
        long = "end-game",
        help = "Enable end-game mode: race for last blocks (enabled by default)"
    )]
    pub end_game: bool,
    #[arg(
        long = "no-end-game",
        help = "Disable end-game mode",
        conflicts_with = "end_game"
    )]
    pub no_end_game: bool,

    #[arg(
        long = "throttle-reprobe",
        help = "Enable throttling re-probe on speed drops (enabled by default)"
    )]
    pub throttle_reprobe: bool,
    #[arg(
        long = "no-throttle-reprobe",
        help = "Disable throttling re-probe",
        conflicts_with = "throttle_reprobe"
    )]
    pub no_throttle_reprobe: bool,

    #[arg(
        long = "content-disposition",
        short = 'C',
        help = "Use server-provided filename from Content-Disposition (enabled by default)"
    )]
    pub content_disposition: bool,

    #[arg(
        long = "no-content-disposition",
        help = "Do not use server-provided Content-Disposition filename"
    )]
    pub no_content_disposition: bool,

    #[arg(
        long = "load-cookies",
        short = 'L',
        help = "Load cookies from Netscape-format cookie file"
    )]
    #[arg(value_name = "FILE")]
    pub load_cookies: Option<String>,

    #[arg(
        long = "save-cookies",
        short = 's',
        help = "Save cookies to file after download"
    )]
    #[arg(value_name = "FILE")]
    pub save_cookies: Option<String>,

    #[arg(
        long = "netrc",
        short = 'n',
        help = "Use .netrc file for authentication"
    )]
    pub netrc: bool,

    #[arg(
        long = "digest",
        help = "Use HTTP Digest authentication (requires --user)"
    )]
    pub digest: bool,

    #[arg(
        long = "cert",
        help = "TLS client certificate (PEM file, may include private key)"
    )]
    #[arg(value_name = "FILE")]
    pub cert: Option<String>,

    #[arg(
        long = "cert-key",
        help = "TLS client certificate private key (PEM file, required if cert does not include the key)"
    )]
    #[arg(value_name = "FILE")]
    pub cert_key: Option<String>,

    #[arg(long = "log", short = 'l', help = "Log to file instead of stderr")]
    #[arg(value_name = "FILE")]
    pub log: Option<String>,

    #[arg(
        long = "on-download-complete",
        help = "Command to run when download completes ({} = file path)"
    )]
    #[arg(value_name = "COMMAND")]
    pub on_download_complete: Option<String>,

    #[arg(
        long = "on-download-error",
        help = "Command to run when download fails ({} = file path)"
    )]
    #[arg(value_name = "COMMAND")]
    pub on_download_error: Option<String>,
}

#[allow(clippy::large_enum_variant)]
#[derive(Subcommand, Debug)]
pub enum Commands {
    #[command(about = "List and control daemon download tasks")]
    Task {
        #[command(subcommand)]
        action: TaskAction,
    },
    #[command(name = "daemon", about = "Manage the download daemon", alias = "d")]
    Daemon(DaemonArgs),

    #[command(
        name = "schedule",
        about = "Manage scheduled downloads",
        alias = "sched",
        alias = "s"
    )]
    Schedule(ScheduleArgs),

    #[command(
        name = "config",
        about = "Manage configuration",
        alias = "cfg",
        alias = "c"
    )]
    Config(ConfigArgs),

    #[command(
        name = "list",
        about = "List all downloads (daemon)",
        hide = true,
        alias = "ls",
        alias = "tasks"
    )]
    List,

    #[command(
        name = "pause",
        about = "Pause a download (daemon)",
        alias = "p",
        hide = true
    )]
    Pause {
        #[arg(help = "Task ID to pause")]
        id: u64,
    },

    #[command(
        name = "resume",
        about = "Resume a paused download (daemon)",
        hide = true,
        alias = "unpause"
    )]
    Resume {
        #[arg(help = "Task ID to resume")]
        id: u64,
    },

    #[command(
        name = "remove",
        about = "Remove a download (daemon)",
        hide = true,
        alias = "rm",
        alias = "delete"
    )]
    Remove {
        #[arg(help = "Task ID to remove")]
        id: u64,
    },

    #[command(
        name = "completions",
        about = "Generate shell completions",
        hide = true
    )]
    Completions {
        #[arg(value_enum, help = "Shell to generate completions for", hide = true)]
        shell: clap_complete::Shell,
    },

    #[command(name = "update", about = "Update zing to the latest version")]
    Update,

    #[command(name = "tui", about = "Launch the terminal UI for downloads")]
    Tui {
        #[arg(long, value_parser = ["classic", "compact", "inspector"], help = "TUI layout (overrides tui.layout)")]
        layout: Option<String>,
        #[arg(long, help = "Keep the TUI open after successful downloads")]
        keep_open: bool,
        #[arg(
            long = "input-file",
            short = 'F',
            value_name = "FILE",
            help = "Read URLs from file (one per line, # for comments)"
        )]
        input_file: Option<String>,
        #[arg(help = "URLs to download")]
        urls: Vec<String>,

        #[arg(
            long = "connections",
            short = 'N',
            help = "Parallel connections (default: adaptive)"
        )]
        connections: Option<usize>,

        #[arg(
            long = "output-dir",
            visible_alias = "dir",
            short = 'W',
            help = "Output directory"
        )]
        dir: Option<PathBuf>,

        #[arg(long = "output", short = 'o', help = "Output filename")]
        output: Option<PathBuf>,

        #[arg(
            long = "max-download-rate",
            short = 'r',
            value_parser = parse_bandwidth,
            default_value = "0",
            help = "Limit download speed (e.g. 2MB; 0 = unlimited)"
        )]
        max_download_rate: u64,

        #[arg(
            long = "max-filesize",
            short = 'S',
            value_parser = parse_bandwidth,
            default_value = "0",
            help = "Max file size (500KB, 2MB, 1GB, 0 = unlimited). Skips download if Content-Length exceeds this."
        )]
        max_filesize: u64,

        #[arg(long = "insecure", short = 'k', help = "Skip TLS verification")]
        insecure: bool,

        #[arg(long = "proxy", short = 'x', help = "HTTP/HTTPS proxy")]
        proxy: Option<String>,

        #[arg(long = "mirror", short = 'm', help = "Mirror URLs for failover")]
        mirror: Vec<String>,

        #[arg(long = "user-agent", short = 'A', help = "Custom User-Agent header")]
        user_agent: Option<String>,

        #[arg(
            long = "header",
            short = 'H',
            help = "Custom HTTP header (e.g. 'User-Agent: MyApp/1.0'). Can be repeated."
        )]
        header: Vec<String>,

        #[arg(
            long = "user",
            short = 'u',
            help = "HTTP basic auth username:password (e.g. 'user:pass' or 'token')"
        )]
        user: Option<String>,

        #[arg(
            long = "digest",
            help = "Use HTTP Digest authentication (requires --user)"
        )]
        digest: bool,

        #[arg(
            long = "retry",
            default_value = "5",
            help = "Max retry attempts per connection"
        )]
        retry: u32,

        #[arg(
            long = "retry-wait",
            default_value = "500",
            help = "Base retry wait in milliseconds (doubles each attempt)"
        )]
        retry_wait: u64,

        #[arg(
            long = "connect-timeout",
            default_value = "30",
            help = "Connection timeout in seconds"
        )]
        connect_timeout: u64,

        #[arg(
            long = "max-time",
            default_value = "300",
            help = "Maximum total transfer time in seconds"
        )]
        max_time: u64,

        #[arg(
            long = "end-game",
            help = "Enable end-game mode: race for last blocks (enabled by default)"
        )]
        end_game: bool,
        #[arg(
            long = "no-end-game",
            help = "Disable end-game mode",
            conflicts_with = "end_game"
        )]
        no_end_game: bool,

        #[arg(
            long = "throttle-reprobe",
            help = "Enable throttling re-probe on speed drops (enabled by default)"
        )]
        throttle_reprobe: bool,
        #[arg(
            long = "no-throttle-reprobe",
            help = "Disable throttling re-probe",
            conflicts_with = "throttle_reprobe"
        )]
        no_throttle_reprobe: bool,

        #[arg(
            long = "load-cookies",
            short = 'L',
            help = "Load cookies from Netscape-format cookie file"
        )]
        load_cookies: Option<String>,

        #[arg(
            long = "save-cookies",
            short = 's',
            help = "Save cookies to file after download"
        )]
        save_cookies: Option<String>,

        #[arg(
            long = "standalone",
            help = "Force standalone mode even if the daemon is running"
        )]
        standalone: bool,

        #[arg(
            long = "max-concurrent",
            default_value = "3",
            help = "Max concurrent downloads in the batch (0 = unlimited)"
        )]
        max_concurrent: usize,

        #[arg(
            long = "content-disposition",
            short = 'C',
            help = "Use server-provided filename from Content-Disposition (enabled by default)"
        )]
        content_disposition: bool,

        #[arg(
            long = "no-content-disposition",
            help = "Do not use server-provided Content-Disposition filename",
            conflicts_with = "content_disposition"
        )]
        no_content_disposition: bool,

        #[arg(
            long = "auto-file-renaming",
            help = "Auto-rename file if exists (e.g. file-1.ext)"
        )]
        auto_file_renaming: bool,

        #[arg(
            long = "allow-overwrite",
            help = "Overwrite existing files without prompting"
        )]
        allow_overwrite: bool,
    },

    #[command(
        name = "nm",
        about = "Native messaging host for the browser extension",
        hide = true
    )]
    Nm,

    #[command(
        name = "extension",
        about = "Manage browser-extension integration",
        alias = "ext"
    )]
    Extension(ExtensionArgs),
}

#[derive(Subcommand, Debug)]
pub enum TaskAction {
    #[command(about = "List daemon download tasks", alias = "ls")]
    List,
    #[command(about = "Pause a task", alias = "p")]
    Pause {
        #[arg(help = "Task ID to pause")]
        id: u64,
    },
    #[command(about = "Resume a paused task", alias = "unpause")]
    Resume {
        #[arg(help = "Task ID to resume")]
        id: u64,
    },
    #[command(about="Remove a task and delete its download and resume files", aliases=["rm","delete"])]
    Remove {
        #[arg(help = "Task ID to remove")]
        id: u64,
    },
}

#[derive(Parser, Debug)]
pub struct ExtensionArgs {
    #[command(subcommand)]
    pub action: ExtensionAction,
}

#[derive(Subcommand, Debug)]
pub enum ExtensionAction {
    #[command(about = "Install the native host for your browsers")]
    Install,

    #[command(about = "Remove the native host from your browsers")]
    Uninstall,
}

#[derive(Parser, Debug)]
pub struct DaemonArgs {
    #[command(subcommand)]
    pub action: DaemonAction,
}

#[derive(Subcommand, Debug)]
pub enum DaemonAction {
    #[command(about = "Start the download daemon in the foreground")]
    Start,

    #[command(about = "Stop the running download daemon")]
    Stop,

    #[command(about = "Install daemon as a systemd user service (auto-start on login)")]
    Install,

    #[command(about = "Remove the systemd user service")]
    Uninstall,

    #[command(about = "Show daemon status")]
    Status,

    #[command(about = "Restart the download daemon")]
    Restart,
}

#[derive(Parser, Debug)]
pub struct ScheduleArgs {
    #[command(subcommand)]
    pub action: ScheduleAction,
}

#[allow(clippy::large_enum_variant)]
#[derive(Subcommand, Debug)]
pub enum ScheduleAction {
    #[command(about = "List all scheduled downloads", alias = "ls")]
    List,

    #[command(about = "Add a scheduled download")]
    Add {
        #[arg(help = "Download URL")]
        url: String,

        #[arg(short = 't', long, help = "Start time in HH:MM format (e.g. 02:00)")]
        at: String,

        #[arg(
            short = 'e',
            long,
            help = "End time in HH:MM (e.g. 07:00). When set, triggers anytime within [at, end) window"
        )]
        end: Option<String>,

        #[arg(long, help = "Days of week (comma-separated, e.g. Mon,Wed,Fri)")]
        days: Option<String>,

        #[arg(short = 'o', long, help = "Output file path")]
        output: Option<String>,

        #[arg(long, short = 'W', help = "Output directory")]
        output_dir: Option<String>,

        #[arg(long, short = 'N', help = "Parallel connections (default: adaptive)")]
        connections: Option<usize>,

        #[arg(long, short = 'k', help = "Skip TLS verification")]
        insecure: bool,

        #[arg(
            long = "max-download-rate",
            short = 'r',
            value_parser = parse_bandwidth,
            default_value = "0",
            help = "Limit download speed (e.g. 2MB; 0 = unlimited)"
        )]
        max_download_rate: u64,

        #[arg(long, short = 'x', help = "HTTP/HTTPS proxy")]
        proxy: Option<String>,

        #[arg(
            long = "header",
            short = 'H',
            help = "Custom HTTP header. Can be repeated."
        )]
        header: Vec<String>,

        #[arg(
            long = "user",
            short = 'u',
            help = "HTTP basic auth username:password (e.g. 'user:pass')"
        )]
        user: Option<String>,

        #[arg(
            long = "referer",
            short = 'R',
            help = "Referer URL (sets the Referer header)"
        )]
        referer: Option<String>,

        #[arg(long = "checksum", short = 'c', help = "Verify checksum")]
        checksum: Option<String>,

        #[arg(
            long = "mirror",
            short = 'm',
            help = "Mirror URLs for failover. Can be repeated."
        )]
        mirror: Vec<String>,

        #[arg(
            long = "max-filesize",
            short = 'S',
            value_parser = parse_bandwidth,
            default_value = "0",
            help = "Max file size (500KB, 2MB, 1GB, 0 = unlimited)"
        )]
        max_filesize: u64,
    },

    #[command(about = "Remove a scheduled download", alias = "rm")]
    Remove {
        #[arg(help = "Schedule entry ID")]
        id: String,
    },
}

#[derive(Parser, Debug)]
pub struct ConfigArgs {
    #[command(subcommand)]
    pub action: ConfigAction,
}

#[derive(Subcommand, Debug)]
pub enum ConfigAction {
    #[command(about = "List all configuration values", alias = "ls")]
    List,

    #[command(about = "Set a configuration value (e.g. zing config set download_dir ~/Downloads)")]
    Set {
        #[arg(help = "Configuration key")]
        key: String,

        #[arg(help = "Configuration value")]
        value: String,
    },

    #[command(about = "Get a configuration value")]
    Get {
        #[arg(help = "Configuration key")]
        key: String,
    },

    #[command(about = "Delete a configuration key", alias = "del", alias = "rm")]
    Delete {
        #[arg(help = "Configuration key")]
        key: String,
    },

    #[command(about = "Interactive configuration editor", alias = "e")]
    Edit,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_bandwidth_plain() {
        assert_eq!(parse_bandwidth("512000"), Ok(512000));
    }

    #[test]
    fn test_parse_bandwidth_b() {
        assert_eq!(parse_bandwidth("512B"), Ok(512));
    }

    #[test]
    fn test_parse_bandwidth_kb() {
        assert_eq!(parse_bandwidth("500KB"), Ok(500 * 1024));
        assert_eq!(parse_bandwidth("500K"), Ok(500 * 1024));
    }

    #[test]
    fn test_parse_bandwidth_mb() {
        assert_eq!(parse_bandwidth("2MB"), Ok(2 * 1024 * 1024));
        assert_eq!(parse_bandwidth("2M"), Ok(2 * 1024 * 1024));
    }

    #[test]
    fn test_parse_bandwidth_gb() {
        assert_eq!(parse_bandwidth("1GB"), Ok(1024u64.pow(3)));
        assert_eq!(parse_bandwidth("1G"), Ok(1024u64.pow(3)));
    }

    #[test]
    fn test_parse_bandwidth_tb() {
        assert_eq!(parse_bandwidth("1TB"), Ok(1024u64.pow(4)));
    }

    #[test]
    fn test_parse_bandwidth_decimal() {
        assert_eq!(parse_bandwidth("1.5MB"), Ok((1.5 * 1024.0 * 1024.0) as u64));
    }

    #[test]
    fn test_parse_bandwidth_errors() {
        assert!(parse_bandwidth("").is_err());
        assert!(parse_bandwidth("abc").is_err());
        assert!(parse_bandwidth("-1").is_err());
        assert_eq!(parse_bandwidth("0"), Ok(0));
    }
}

#[cfg(test)]
mod curl_compat_tests {
    use super::*;
    use clap::Parser;

    fn parse(argv: &[&str]) -> Args {
        let mut full = vec!["zing", "--standalone"];
        full.extend_from_slice(argv);
        full.push("https://example.com/res");
        Args::parse_from(full)
    }

    /// `-d` must mean `--data` (curl), not `--dir`.
    #[test]
    fn short_d_is_data_not_dir() {
        let a = parse(&["-d", "x=1"]);
        assert_eq!(a.data, vec!["x=1".to_string()]);
        assert!(a.dir.is_none(), "-d must not set the output directory");

        // The directory is still reachable by its long form and by -W, the
        // only letter free in both zing and curl.
        for argv in [["--dir", "/tmp"], ["--output-dir", "/tmp"], ["-W", "/tmp"]] {
            let a = parse(&argv);
            assert_eq!(
                a.dir.as_deref(),
                Some(std::path::Path::new("/tmp")),
                "{argv:?} should set the output directory"
            );
        }
    }

    #[test]
    fn data_is_repeatable() {
        let a = parse(&["-d", "x=1", "-d", "y=2", "--data", "z=3"]);
        assert_eq!(a.data, vec!["x=1", "y=2", "z=3"]);
    }

    #[test]
    fn get_and_head_flags() {
        assert!(parse(&["-G", "-d", "x=1"]).get);
        assert!(parse(&["-I"]).head);
        assert!(parse(&["--head"]).head);
    }
}

#[cfg(test)]
mod task_interface_tests {
    use super::*;
    #[test]
    fn task_group_and_legacy_aliases_preserve_actions_and_ids() {
        for (verb, aliases) in [
            ("list", vec!["list", "ls", "tasks"]),
            ("pause", vec!["pause", "p"]),
            ("resume", vec!["resume", "unpause"]),
            ("remove", vec!["remove", "rm", "delete"]),
        ] {
            for grouped in [false, true] {
                let names = if grouped { vec![verb] } else { aliases.clone() };
                for name in names {
                    let mut argv = vec!["zing"];
                    if grouped {
                        argv.push("task");
                    }
                    argv.push(name);
                    if verb != "list" {
                        argv.push("42");
                    }
                    let args = Args::try_parse_from(argv).unwrap();
                    let actual = match args.command.unwrap() {
                        Commands::Task { action } => match action {
                            TaskAction::List => ("list", 0),
                            TaskAction::Pause { id } => ("pause", id),
                            TaskAction::Resume { id } => ("resume", id),
                            TaskAction::Remove { id } => ("remove", id),
                        },
                        Commands::List => ("list", 0),
                        Commands::Pause { id } => ("pause", id),
                        Commands::Resume { id } => ("resume", id),
                        Commands::Remove { id } => ("remove", id),
                        _ => panic!("wrong command"),
                    };
                    assert_eq!(actual, (verb, if verb == "list" { 0 } else { 42 }));
                }
            }
        }
    }
}

# zing

> **Beta:** zing is still in active development.

A modern HTTP download manager and client with segmented concurrent downloads, adaptive connections, and intelligent server probing.

```
zing https://example.com/file.zip
```

## Contents

- [zing](#zing)
  - [Contents](#contents)
  - [Command help](#command-help)
  - [How it works](#how-it-works)
  - [Install](#install)
      - [Install script (Linux/macOS)](#install-script-linuxmacos)
      - [Download pre-built binary](#download-pre-built-binary)
      - [Build from source](#build-from-source)
  - [Quick start](#quick-start)
  - [Features](#features)
    - [Downloading](#downloading)
    - [Terminal UI (TUI)](#terminal-ui-tui)
    - [Daemon](#daemon)
    - [Scheduled downloads](#scheduled-downloads)
    - [Resume](#resume)
    - [Pipe mode](#pipe-mode)
    - [Browser Extension](#browser-extension)
    - [Cookies \& Authentication](#cookies--authentication)
    - [Event hooks](#event-hooks)
    - [Logging](#logging)
    - [Configuration](#configuration)
    - [Completions](#completions)
    - [Update \& Uninstall](#update--uninstall)
  - [Comparison](#comparison)
  - [Architecture](#architecture)
  - [Design](#design)

## Command help

`zing --help` and `zing -h` show a concise overview and common options. Use
`zing --help all` for every option, or a topic: `download`, `http`, `auth`,
`connection`, `tls`, `output`, or `advanced`. `zing --help topics` lists the topics.
Command-specific help stays available, for example `zing task --help`,
`zing task remove --help`, and `zing schedule --help`.

Daemon task controls use the singular `task` group:

```sh
zing task list
zing task pause 1
zing task resume 1
zing task remove 1
```

`task remove` deletes the task's download and resume files. The existing root
commands (`list`, `pause`, `resume`, `remove`) and their aliases remain accepted
for compatibility. Existing download flags and their meanings are unchanged.

## How it works

```
zing https://example.com/file.zip

→ checks if daemon is running
  running?  proxies to daemon, shows progress, exits
  absent?  downloads directly (like curl)
```

## Install

#### Install script (Linux/macOS)

```bash
curl -fsSL https://raw.githubusercontent.com/TharukRenuja/zing/main/install.sh | sh
```

Optionally sets up zing-daemon as a systemd service. Installs to `/usr/local/bin`.

#### Download pre-built binary

Grab the latest release from [Releases](https://github.com/TharukRenuja/zing/releases/latest).

- Linux: `zing-latest-{arch}-linux.tar.gz`
- macOS: `zing-latest-{arch}-mac.dmg`
- Windows: `zing-latest-windows.msi`

#### Build from source

```bash
cargo build --release
./target/release/zing --help
```

## Quick start

```bash
# Download a file (auto-named from URL)
zing https://example.com/file.zip

# Save to a specific filename / directory
zing -o myfile.zip https://example.com/file.zip
zing -d downloads/ https://example.com/file.zip

# Rate limit to 2 MB/s
zing -r 2MB https://example.com/file.zip

# Skip TLS verification
zing -k https://example.com/file.zip

# Verify checksum after download
zing -c d41d8cd98f00b204e9800998ecf8427e https://example.com/file.zip

# Use a proxy
zing -x http://user:pass@proxy:8080 https://example.com/file.zip

# Mirror URLs for failover
zing -m https://mirror1.example.com/file.zip https://example.com/file.zip

# Schedule bandwidth (8AM: 500KB/s, 6PM: 2MB/s)
zing -b "08:00,500KB 18:00,2MB" https://example.com/file.zip

# Custom headers and User-Agent
zing -H "Authorization: Bearer token" https://example.com/private.zip
zing -A "MyApp/1.0" https://example.com/file.zip

# Auto-rename if file exists (file-1.ext, file-2.ext, …)
zing --auto-file-renaming https://example.com/file.zip

# Overwrite an existing file without prompting
zing --allow-overwrite https://example.com/file.zip

# Use the server's Content-Disposition filename (on by default; disable with --no-content-disposition)
zing -C https://example.com/download

# Download multiple files concurrently (default: 3 at a time)
zing --max-concurrent 3 url1 url2 url3

# Launch the interactive terminal UI
zing tui url1 url2 url3

# Progress output: bar (default), json, or none
zing --progress json https://example.com/file.zip

# Use a Metalink file for mirrors + checksums
zing -M file.meta4

# Dry-run: show URLs without downloading
zing --dry-run https://example.com/file.zip

# Force standalone mode (skip daemon even if running)
zing --standalone https://example.com/file.zip
```

## Features

### Downloading

<details>
<summary>Segmented downloads, probing, throttling, rate limits</summary>

- **Segmented concurrent downloads** with adaptive connection count (measure-then-decide) instead of a fixed static split
- **Server probing** → measures RTT, protocol, and bandwidth to pick the best download strategy
- **Throttling detection** → if speed drops too low, re-probes and fails over to mirrors
- **End-game mode** → remaining connections race for the last few blocks to minimize tail latency
- **HTTP/1.1, HTTP/2, and HTTP/3** via reqwest
- **Happy Eyeballs DNS** (IPv6-first) and mirror pre-probing by RTT
- **Efficient disk writes** → lock-free `pwrite`, write cache with full-block flushes, `fallocate` pre-allocation on Linux
- **Metalink (.meta4)** with per-block hash validation during download
- **Token bucket rate limiter** and **bandwidth scheduling** for time-of-day limits
- **Retry with exponential backoff + jitter** and multi-URL mirror fallback
- **Checksum verification** (auto-detect by length), **digest auth** (RFC 7616), **TLS client certificates**
- **Auto-naming** from URL or server (Content-Disposition on by default), **conflict handling** that asks before overwriting when a terminal is attached and overwrites silently otherwise — the same default as curl and aria2 (or `--auto-file-renaming` / `--allow-overwrite`), **dry-run** preview

</details>

### Terminal UI (TUI)

<details>
<summary>Interactive terminal UI for multiple concurrent downloads</summary>

`zing tui` launches a full-screen terminal UI for managing several downloads at once — in-process (standalone) or proxied through the daemon.

```bash
# Launch with URLs
zing tui https://example.com/file1.zip https://example.com/file2.zip

# With download settings
zing tui -W downloads/ -N 8 -r 2MB https://example.com/file.zip

# Standalone even if the daemon is running
zing tui --standalone https://example.com/file.zip
```

The TUI supports these download flags (see the limitations below):

| Flag | Description |
| --- | --- |
| `-N, --connections` | Max parallel connections per download (default: automatic) |
| `-W, --dir` | Output directory |
| `-o, --output` | Output filename |
| `-r, --max-download-rate` | Max download rate (500KB, 2MB, 1.5GB, 0 = unlimited) |
| `-S, --max-filesize` | Max file size; skips download if Content-Length exceeds this |
| `-k, --insecure` | Skip TLS verification |
| `-x, --proxy` | HTTP/HTTPS proxy |
| `-m, --mirror` | Mirror URLs for failover |
| `-A, --user-agent` | Custom User-Agent header |
| `-H, --header` | Custom HTTP header (repeatable) |
| `-u, --user` | HTTP basic auth `username:password` or `token` |
| `--digest` | Use HTTP Digest auth (requires `--user`) |
| `--retry` | Max retry attempts per connection (default: 5) |
| `--retry-wait` | Base retry wait in ms (doubles each attempt) |
| `--connect-timeout` | Connection timeout in seconds |
| `--max-time` | Maximum total transfer time in seconds |
| `--end-game` / `--no-end-game` | Toggle end-game mode |
| `--throttle-reprobe` / `--no-throttle-reprobe` | Toggle throttling re-probe |
| `-L, --load-cookies` | Load cookies from Netscape-format file |
| `-s, --save-cookies` | Save cookies to file after download |
| `--standalone` | Force standalone mode even if the daemon is running |
| `--max-concurrent` | Max concurrent downloads (default: 3, 0 = unlimited) |
| `-C, --content-disposition` / `--no-content-disposition` | Use / ignore server-provided filename |
| `--auto-file-renaming` | Auto-rename file if it exists (e.g. `file-1.ext`) |
| `--allow-overwrite` | Overwrite existing files without prompting |

**Keys**

| Key | Action |
| --- | --- |
| `q` | Quit |
| `j` / `k` | Select task |
| `p` | Pause / resume selected |
| `P` | Pause / resume all |
| `x` | Stop selected |
| `r` | Remove selected |
| `a` | Add a URL using this session’s launch options |
| `v` | Cycle classic, compact, and inspector layouts for this session |
| `l` / `?` | Open activity / help |
| `R` | Retry selected failed download |
| `s` / `x` | Stop selected; retain partial files |
| `o` | Keep open after completion (works during a transfer too) |

The selected download shows progress, size, source, peak speed, blocks, and connection details. Classic uses a spacious horizontal summary with Peak grouped just before Blocks on the right and a Saving to line below, followed by equal-height Connections and Downloads panels with more width for Downloads. Compact reads selected details line by line with left-aligned values and Destination last, with connections directly below and the FILE/STATUS/DONE table alongside. Inspector highlights the entire two-line queue entry and uses entries with transferred size between status and percentage, plus a detailed pane containing source, destination, and connections. Speed is immediately left of ETA in horizontal summaries, or immediately above it in stacked details. Completed transfers omit live rate/ETA and show Complete once in the selected pane; retained connection rows become Connection history. Narrow terminals use a stacked layout with the same controls. Panel positions follow terminal dimensions rather than file or log counts: the download list fills the available height, the selected summary grows when narrow, connections remain bounded and scrollable, and activity stays above the footer. Expanded activity uses the entire content area, with colored severity tags and wrapped messages.

Save your preference in the normal zing configuration:

```sh
zing config set tui.layout classic       # classic, compact, inspector
zing config set tui.auto_close on_success # on_success or never
zing config set tui.close_delay_seconds 5 # 0–86400 seconds
zing tui --layout inspector --keep-open https://example.com/file.zip
```

`zing config edit` also offers these settings. `--layout` overrides the saved layout; `v` changes only the current session. After every download succeeds, the TUI closes after five seconds by default. Press `o` at any time to stay open, or use `--keep-open`. Typing a URL, opening help/activity, or confirming removal resets the countdown. Empty queues, failures, paused downloads, and stopped downloads stay open.

**Options and feature support.** Explicit command-line flags take priority over saved defaults, then built-in defaults. Plain downloads and TUI launches share saved connections, proxy, rate, concurrency, retries, timeouts, end-game, re-probe, content-disposition, and file-conflict preferences. The TUI uses safe auto-renaming when overwrite is not requested, because it has no file-conflict prompt. URLs added or retried in the TUI inherit the launch options; daemon mode also forwards Digest credentials and cookie file options.

The TUI manages HTTP(S) file downloads. It does not expose every CLI workflow: request bodies/custom methods, stdout piping, checksum/Metalink workflows, scheduling, and other specialized commands remain CLI operations. Launch options are not editable mid-transfer in this version: use pause/resume/stop/remove/retry controls, or start a new session to change connection counts, rates, headers, or proxy settings. Selecting a layout changes presentation only. In daemon mode, the launch concurrency limit applies to the daemon’s shared queue; active downloads finish normally when the limit is lowered. Stop and removal retain downloaded files and resume state.

</details>

### Daemon

<details>
<summary>Background downloads, task management, JSON-RPC</summary>

The daemon runs downloads in the background so they continue even after you close the terminal. Any `zing download` command automatically detects the daemon and proxies through it. Use `--standalone` to force direct download even when the daemon is running.

```bash
# Start / stop / restart
zing daemon start    # foreground
zing daemon stop
zing daemon restart
zing daemon status   # Unix only (systemd)

# Manage tasks
zing task list
zing task pause <id>
zing task resume <id>
zing task remove <id>

# Install systemd service (Unix only)
zing daemon install
zing daemon uninstall
```

</details>

### Scheduled downloads

<details>
<summary>Cron-like day/time triggers</summary>

The daemon must be running.

```bash
# Download at a specific time
zing schedule add https://example.com/file.zip --at 02:00

# Within a time window, on specific days
zing schedule add https://example.com/file.zip --at 00:00 --end 07:00 --days Mon,Wed,Fri

# List / remove schedules
zing schedule list
zing schedule remove <id>
```

</details>

### Resume

<details>
<summary>Control file resume + daemon resume command</summary>

zing saves state to a `.zing` control file on exit. Re-running the same URL resumes.

```
zing https://example.com/large-file.zip
  ^C  → saves state, exits
  zing https://example.com/large-file.zip  → resumes
```

For daemon-managed downloads:

```
zing task resume <id>
```

</details>

### Pipe mode

<details>
<summary>Direct piping, script execution, and app install</summary>

`-p` / `--pipe` outputs content to stdout (suppressing all logs), optionally auto-piping to a command.

```bash
# Raw pipe
zing -p https://example.com/script.sh | sh

# Auto-pipe to interpreters
zing -p=sh     https://example.com/script.sh      # sh -s
zing -p=bash   https://example.com/script.sh      # bash -s
zing -p=python https://example.com/script.py      # python3
zing -p=node   https://example.com/script.js      # node

# Extract archives / install
zing -p=tar     https://example.com/pkg.tar.gz     # tar -xzf -
zing -p=app     https://example.com/tool.AppImage  # → ~/.local/bin (chmod +x)
zing -p=install https://example.com/tool.tar.gz    # extracts → ~/.local/bin/<name>
```

</details>

### Browser Extension

<details>
<summary>Intercept browser downloads and send them to zing</summary>

The [zing Interceptor](https://github.com/TharukRenuja/zing-interceptor) extension monitors your browser's downloads and redirects them to the zing daemon via Native Messaging.

```bash
# 1. Install native host manifests
zing extension install

# 2. Install the extension in your browser
#    Chrome/Edge: load unpacked from dist/chrome/
#    Firefox: install from AMO or load dist/firefox/
```

Features: auto-intercept downloads, manual URL popup, file type filtering, enable/disable toggle.

</details>

### Cookies & Authentication

<details>
<summary>Cookie files, .netrc, basic/digest auth, TLS certs</summary>

```bash
# Cookie jars (Netscape format)
zing -L cookies.txt https://example.com/file.zip               # load cookies
zing -s cookies.txt https://example.com/file.zip               # save cookies
zing -L cookies.txt -s cookies.txt https://example.com/...     # both

# .netrc auth
zing -N https://example.com/private.zip

# Basic auth (or bearer token with 'token:')
zing -u user:pass https://example.com/private.zip

# Digest auth (RFC 7616 MD5-sess)
zing --digest -u user:pass https://example.com/private.zip

# TLS client certificates
zing --cert client.pem --cert-key client-key.pem https://example.com/private.zip
```

</details>

### Event hooks

<details>
<summary>Run commands when downloads finish or fail</summary>

`{}` is replaced with the file path.

```bash
zing --on-download-complete "notify-send 'Done: {}'" https://example.com/file.zip
zing --on-download-error  "echo 'Failed: {}' >> ~/failures.log" https://example.com/file.zip
```

</details>

### Logging

Human download results use the same binary units as live progress (`KiB`, `MiB`,
`GiB`) and label average speed as `avg`. Filenames use the terminal foreground;
cyan marks active progress, green success, yellow pauses/warnings, and red failures.
Set `NO_COLOR=1` to disable styling. Redirected human output is plain text.
Download status is written to stderr; response bodies and JSON progress remain on
stdout. `--quiet` hides live progress while retaining the final outcome.

Ctrl+C in standalone mode saves partial downloads and resume state before exiting.
When connected to the daemon, Ctrl+C detaches the CLI display and leaves downloads
running; use `zing task pause ID` to pause a daemon transfer.
Both modes clear the live display before printing ordered results. Daemon-owned
transfers are labelled **Running in background** or **Queued in background**
with their task IDs; exiting the view never pauses them automatically.

The TUI shows its ownership mode and uses `q quit & save` in standalone mode or
`q detach` when connected to the daemon. After restoring the terminal, it prints
the same transfer statuses as the CLI. Run `zing tui` without URLs to attach to
existing daemon tasks. TUI sizes and speeds use binary units (`KiB`, `MiB`), and
`NO_COLOR` disables its palette as well as CLI styling.

Use `zing tui -F urls.txt` to load the same URL-list format as CLI mode. Batch
sessions show the input filename and simultaneous-download limit. Press `d` for
a read-only options view with effective settings and their origin (command line,
saved configuration, default, UI policy, or daemon task). Relevant limits and
verification status appear with the selected download, while activity records
state transitions, resumed transfers, resolved filenames, and server restrictions.
Credentials and header/cookie values are not included in the options view;
activity URLs hide credentials and signed parameters. Opening an existing daemon
queue preserves its concurrency limit unless `--max-concurrent` is explicit.

<details>
<summary>Log to file instead of stderr</summary>

```bash
zing -l download.log https://example.com/file.zip
```

</details>

### Configuration

<details>
<summary>Config file, keys, and commands</summary>

```bash
zing config edit     # interactive wizard
zing config list     # or: config get <key>
zing config set download_dir "~/Downloads"
zing config delete download_dir
```

Config file: `~/.config/zing/config.json` (Linux/macOS) or `%APPDATA%\zing\config.json` (Windows)

```json
{
  "download_dir": "~/Downloads",
  "prompt_location": false,
  "update_check_interval_days": 7,
  "max_concurrent_downloads": 3,
  "end_game": true,
  "throttle_reprobe": true
}
```

| Key | Default | Description |
| --- | --- | --- |
| `download_dir` | `~/Downloads` | Default download directory |
| `prompt_location` | `false` | Ask for download location before each download |
| `update_check_interval_days` | `7` | Days between update checks (`0` = disabled) |
| `max_concurrent_downloads` | `3` | Max parallel downloads (`0` = unlimited) |
| `end_game` | `true` | End-game mode: remaining connections race for the last blocks |
| `throttle_reprobe` | `true` | Re-probe server when speed drops too low |

</details>

### Completions

<details>
<summary>Generate shell completions</summary>

```bash
zing completions bash
zing completions zsh
zing completions fish
zing completions powershell
```

</details>

### Update & Uninstall

<details>
<summary>Updating and removing zing</summary>

```bash
# Check for updates and apply
zing update

# Uninstall via script
zing -p https://raw.githubusercontent.com/TharukRenuja/zing/main/uninstall.sh | sh

# Or manually: remove binaries, ~/.config/zing, and the daemon service
# Windows: use Add/Remove Programs for the NSIS installer
```

</details>

## Comparison

| Capability | zing | aria2 | curl | wget2 | gopeed |
| --- | --- | --- | --- | --- | --- |
| HTTP/1.1 + H2 + H3 | Yes | H1.1 | Yes | H1.1 + H2 | H1.1 + H2 |
| Segmented concurrent download | Yes (adaptive) | Static split | No | Partial (H2 chunked) | Static split |
| Adaptive connection count | Yes | No | No | No | No |
| Server intelligence probe | Yes | No | No | No | No |
| Throttle detection → re-probe | Yes | No | No | No | No |
| Rate limiting | Yes | Yes | Yes (`--limit-rate`) | Yes | Yes |
| Bandwidth scheduling (time-of-day) | Yes | No | No | No | No |
| Mirror failover | Yes | Multi-URL | No | No | No |
| Metalink | .meta4 parser | Yes | No | No | No |
| Checksum verification | Auto-detect | Yes | No | No | No |
| End-game mode | Yes | No | No | No | No |
| Per-block hash validation | Yes | Metalink only | No | No | No |
| Pipe / script output | Yes | No | Yes | No | No |
| Terminal UI (TUI) | Yes | No | No | No | No |
| Daemon + RPC | Yes | JSON-RPC | No | No | Web |
| Scheduled downloads | Yes | No | No | No | No |
| Resume | Control file + RPC | `.aria2` | `-C -` | Yes | Yes |
| Happy Eyeballs DNS | Yes | Yes | Yes | No | No |

## Architecture

5 crates in a workspace:

- **core** → Download engine: probe, segment management, adaptive connections, rate limiting, retry, bandwidth scheduling, connection pool, cookie store, cross-platform IPC (transport layer), plus checksum verification, filename extraction, metalink parsing, bandwidth and digest-auth utilities
- **cli** → CLI frontend with progress bar, daemon auto-detection, checksum verification, config/schedule management, pipe modes, cookie/netrc auth, event hooks
- **tui** → Terminal UI: task list, per-connection view, pause/resume/stop/remove, add-URL prompt, logs panel
- **daemon** → JSON-RPC server for background and scheduled downloads (Unix socket on Linux, TCP on Windows)

## Design

- **Pwrite over mmap** → sequential streaming writes benefit from `pwrite`'s direct kernel path; mmap adds page-fault overhead for write-once workloads
- **reqwest over hyper** → HTTP/2 ALPN negotiation, HTTP/3 via quinn, connection pooling, and proxy support out of the box
- **Unix socket over TCP (Linux)** → no port conflicts, filesystem permissions control access, no network exposure
- **TCP fallback (Windows)** → daemon uses TCP on 127.0.0.1 with a random port stored in `%APPDATA%\zing\daemon.port`

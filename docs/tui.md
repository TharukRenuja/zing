<!--
title: Terminal UI (TUI)
section: Guides
order: 6
desc: Interactive terminal UI — selected download diagnostics, connections, task navigation, activity, and daemon integration.
keywords: zing, tui, terminal, ratatui, keybindings, connections, downloads, logs
-->

# Terminal UI (TUI)

`zing tui` manages downloads in a full-screen terminal. The selected download's
technical details remain visible above the download list.

## Launch

```bash
zing tui
zing tui https://example.com/file1.zip https://example.com/file2.zip
zing tui -W downloads/ -N 8 -r 2MB https://example.com/file.zip
zing tui --standalone https://example.com/file.zip
```

See the [CLI reference](cli.md) for download options.

## Layout

```text
zing 0.3.0                              1 active · 1 paused · 1 queued
ubuntu.iso                                                     Active
████████████████████                                           50.0%
1.2 GB / 2.4 GB                                12.8 MB/s  ETA 1m36s
releases.ubuntu.com · Peak 18.0 MB/s · Blocks 19200/38400
 Connections · 4 ────────────────────────────────────────────────────
#  HOST                      SPEED          RECEIVED       STATE
0  203.0.113.1               3.4 MB/s       300.0 MB       active
1  203.0.113.2               3.1 MB/s       300.0 MB       active
2  203.0.113.3               3.3 MB/s       300.0 MB       active
3  203.0.113.4               3.0 MB/s       300.0 MB       active
 Downloads · 1 / 3 ──────────────────────────────────────────────────
   FILE                                         STATUS      DONE
>  ubuntu.iso                                   Active      50.0%
   photos.tar.zst                               Paused      34.0%
   manual.pdf                                   Queued      —
WARN: Server requested a retry after 5s
j/k select  p pause  a add  l activity  ? help  q quit
```

Illustrative values. The header describes the **selected** download, rather than
a synthetic aggregate task. Speed sits immediately to the left of ETA at the
right edge; transferred and total bytes stay on the left. A compact line shows
peak speed and completed/total blocks. The source host and end-game indicator
appear when space and state allow.

The task list is always allocated space before diagnostics. The minimum terminal
size is **40×20**. Narrow terminals put size and speed/ETA on separate lines and
omit the connection table's received-bytes column. Use `[` and `]` to inspect
connections that do not fit. Task selection scrolls the list automatically.

There is no separate Stats panel or second block-percentage gauge. The activity
line shows a recent log, action feedback, or the selected task's failure reason.
`l` expands the activity history; `?` opens help.

## Keybindings

| Key | Action |
|-----|--------|
| `j` / `↓`, `k` / `↑` | Select next / previous download |
| `p` / `Space` | Pause / resume the selected active download |
| `P` | Pause running downloads, or resume paused downloads |
| `[` / `]` | Scroll the selected download's connection rows |
| `a` | Add an HTTP(S) URL, when a task factory is available |
| `R` | Retry a failed download using its URL and the current factory options |
| `x` / `s` | Stop the selected active or queued download; retain its partial file |
| `r` | Confirm removal from the list; active downloads stop, files are retained |
| `l` | Open / close activity |
| `?` | Open / close help |
| `Esc` | Cancel input/confirmation or close an overlay; otherwise quit |
| `q` / `Ctrl+C` | Quit outside URL input |

In the removal prompt, **Enter confirms** and **Esc cancels**. Removal lets the
local worker flush partial data and resume state rather than aborting it
immediately.

While activity is open, use `↑`/`↓` or `k`/`j` to scroll, `PageUp`/`PageDown` for
larger steps, and `Home`/`End` for the oldest/newest captured messages. The ring
buffer retains up to 2000 lines.

## Adding and retrying downloads

Press `a`, enter a complete `http://` or `https://` URL, and press Enter. Invalid
URLs remain in the prompt with an error. `Esc` or `Ctrl+C` cancels entry; printable
keys such as `q` are part of the URL. Background snapshots continue updating while
you type, and slow daemon requests do not block other downloads or keyboard input.

A failed transfer keeps its failure state and reason. An unknown size is shown as
`unknown`/`—`, not a completed percentage. Press `R` to retry a failed download;
the old entry is replaced only after the factory successfully creates a new task.
If creation fails, the original failed entry remains available for inspection.

## Lifecycle and daemon integration

The TUI stays open when downloads finish so you can inspect results or add another
URL. Use `q` to leave; there is no automatic completion countdown.

When a daemon is running, tasks are controlled through RPC. Snapshots are requested
at 250 ms intervals with at most one outstanding request per task. Leaving the TUI
does not stop daemon-managed downloads. File-preserving stop and removal use
`zing.halt` and `zing.forget` on the matching daemon. With an older daemon that
lacks these operations, a pause is requested instead; a removed entry is hidden
locally but its record remains in the daemon. Files are never deleted as a fallback.

In standalone mode, downloads run in-process. Quitting requests a graceful shutdown
so resumable partial files are retained. All local workers share a five-second
shutdown deadline; stalled workers are aborted after that deadline. The terminal
is restored on normal exit, errors, and panics.

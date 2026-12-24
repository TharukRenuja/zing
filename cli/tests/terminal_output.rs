#![cfg(unix)]
use indicatif::{InMemoryTerm, TermLike};
use std::{
    fs::File,
    io::{Read, Write},
    net::TcpListener,
    os::{
        fd::{AsRawFd, FromRawFd},
        unix::process::CommandExt,
    },
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};

#[test]
fn ctrl_c_clears_multiple_bars_and_preserves_a_clean_shell_prompt() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    listener.set_nonblocking(true).unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let stopping = stop.clone();
    let stall = Arc::new(AtomicBool::new(false));
    let stall_server = stall.clone();
    let server = std::thread::spawn(move || {
        while !stopping.load(Ordering::Relaxed) {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    let stalled = stall_server.load(Ordering::Relaxed);
                    std::thread::spawn(move || {
                        let mut request = Vec::new();
                        let mut buf = [0; 1024];
                        while !request.windows(4).any(|w| w == b"\r\n\r\n") {
                            match stream.read(&mut buf) {
                                Ok(0) | Err(_) => return,
                                Ok(n) => request.extend_from_slice(&buf[..n]),
                            }
                        }
                        let text = String::from_utf8_lossy(&request);
                        let path = text
                            .split_whitespace()
                            .nth(1)
                            .unwrap_or("/file")
                            .trim_start_matches('/');
                        let range = text
                            .lines()
                            .find_map(|line| {
                                line.strip_prefix("Range: ")
                                    .or_else(|| line.strip_prefix("range: "))
                            })
                            .map(str::trim);
                        let (start, end) = range
                            .and_then(|range| range.strip_prefix("bytes="))
                            .and_then(|range| range.split_once('-'))
                            .map(|(a, b)| {
                                (
                                    a.parse::<usize>().unwrap(),
                                    if b.is_empty() {
                                        1048575
                                    } else {
                                        b.parse::<usize>().unwrap().min(1048575)
                                    },
                                )
                            })
                            .unwrap_or((0, 1048575));
                        let length = end - start + 1;
                        let ranged = if range.is_some() {
                            format!("Content-Range: bytes {start}-{end}/1048576\r\n")
                        } else {
                            String::new()
                        };
                        let status = if range.is_some() {
                            "206 Partial Content"
                        } else {
                            "200 OK"
                        };
                        let filename_path = if path.starts_with("three") {
                            "three"
                        } else {
                            path
                        };
                        let header=format!("HTTP/1.1 {status}\r\nContent-Length: {length}\r\n{ranged}Content-Disposition: attachment; filename=\"long-文件-©-{filename_path}.bin\"\r\nConnection: close\r\n\r\n");
                        if stream.write_all(header.as_bytes()).is_err() {
                            return;
                        }
                        for offset in (0..length).step_by(16384) {
                            if stream
                                .write_all(&vec![b'Z'; 16384.min(length - offset)])
                                .is_err()
                            {
                                return;
                            }
                            if stalled && range != Some("bytes=0-65535") && offset == 65536 {
                                std::thread::sleep(Duration::from_secs(15));
                            }
                            if range != Some("bytes=0-65535") && path != "fast" {
                                std::thread::sleep(Duration::from_millis(40));
                            }
                        }
                    });
                }
                Err(_) => std::thread::sleep(Duration::from_millis(5)),
            }
        }
    });
    for (width, mixed, queued) in [
        (40, false, false),
        (80, false, false),
        (120, false, false),
        (80, true, false),
        (120, false, true),
        (100, false, false),
    ] {
        stall.store(width == 100, Ordering::Relaxed);
        let root = tempfile::tempdir().unwrap();
        let config = root.path().join("config");
        std::fs::create_dir(&config).unwrap();
        std::fs::write(
            config.join("config.json"),
            r#"{"update_check_interval_days":null}"#,
        )
        .unwrap();
        let mut master_fd = 0;
        let mut slave_fd = 0;
        let mut size = libc::winsize {
            ws_row: 40,
            ws_col: width,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        assert_eq!(
            unsafe {
                libc::openpty(
                    &mut master_fd,
                    &mut slave_fd,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    &mut size,
                )
            },
            0
        );
        let mut master = unsafe { File::from_raw_fd(master_fd) };
        let slave = unsafe { File::from_raw_fd(slave_fd) };
        unsafe {
            libc::fcntl(master.as_raw_fd(), libc::F_SETFL, libc::O_NONBLOCK);
        }
        let mut command = Command::new(
            std::env::var_os("ZING_TEST_BINARY")
                .unwrap_or_else(|| env!("CARGO_BIN_EXE_zing").into()),
        );
        command.args(["--standalone", "-W"]).arg(root.path()).args([
            format!(
                "http://127.0.0.1:{port}/{}",
                if mixed { "fast" } else { "one" }
            ),
            format!("http://127.0.0.1:{port}/two"),
            format!(
                "http://127.0.0.1:{port}/three{}",
                if queued {
                    "gAAAAEncodedToken".repeat(12)
                } else {
                    String::new()
                }
            ),
        ]);
        if queued {
            command.args(["--max-concurrent", "1"]);
        }
        command
            .env("ZING_CONFIG_DIR", config)
            .env("TERM", "xterm-256color")
            .env_remove("NO_COLOR");
        if width == 80 {
            command.env("NO_COLOR", "1");
        }
        for proxy in [
            "HTTP_PROXY",
            "HTTPS_PROXY",
            "ALL_PROXY",
            "http_proxy",
            "https_proxy",
            "all_proxy",
        ] {
            command.env_remove(proxy);
        }
        command
            .stdin(Stdio::from(slave.try_clone().unwrap()))
            .stdout(Stdio::from(slave.try_clone().unwrap()))
            .stderr(Stdio::from(slave));
        unsafe {
            command.pre_exec(|| {
                if libc::setsid() < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                if libc::ioctl(0, libc::TIOCSCTTY as libc::c_ulong, 0) < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let mut child = command.spawn().unwrap();
        let mut captured = Vec::new();
        let started = Instant::now();
        let mut interrupted = false;
        let status = loop {
            let mut buf = [0; 16384];
            while let Ok(n) = master.read(&mut buf) {
                if n == 0 {
                    break;
                }
                captured.extend_from_slice(&buf[..n]);
            }
            let names = [if mixed { "fast" } else { "one" }, "two", "three"];
            let ready_count = names
                .iter()
                .filter(|name| {
                    File::open(root.path().join(format!("long-文件-©-{name}.bin")))
                        .and_then(|mut file| {
                            let mut bytes = [0; 1024];
                            file.read_exact(&mut bytes)?;
                            Ok(bytes == [b'Z'; 1024])
                        })
                        .unwrap_or(false)
                })
                .count();
            let ready = ready_count >= if queued { 1 } else { 3 };
            if !interrupted && ready && started.elapsed() > Duration::from_millis(700) {
                master.write_all(b"\x03").unwrap();
                interrupted = true;
            }
            if let Some(status) = child.try_wait().unwrap() {
                break status;
            }
            if started.elapsed() > Duration::from_secs(10) {
                child.kill().unwrap();
                child.wait().unwrap();
                panic!("CLI did not exit after Ctrl+C");
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        let mut buf = [0; 16384];
        while let Ok(n) = master.read(&mut buf) {
            if n == 0 {
                break;
            }
            captured.extend_from_slice(&buf[..n]);
        }
        assert!(interrupted, "fixture completed before exercising Ctrl+C");
        assert!(status.success(), "{}", String::from_utf8_lossy(&captured));
        let raw = String::from_utf8_lossy(&captured);
        if width == 80 {
            for style in ["\x1b[33m", "\x1b[36m", "\x1b[1m"] {
                assert!(!raw.contains(style), "NO_COLOR emitted {style:?}");
            }
        } else {
            assert!(
                raw.contains("\x1b[33m"),
                "paused status should use warning color"
            );
        }

        let terminal = InMemoryTerm::new(40, width);
        terminal
            .write_line(&format!("COMMAND {}", "long-command-argument ".repeat(12)))
            .unwrap();
        terminal
            .write_str(&String::from_utf8_lossy(&captured))
            .unwrap();
        terminal.write_line("PROMPT").unwrap();
        let screen = terminal.contents();
        assert!(screen.contains("COMMAND"), "width {width}:\n{screen}");
        let rows: Vec<_> = screen.lines().collect();
        let first_result = rows
            .iter()
            .position(|row| {
                row.contains("Paused") || row.contains("Not started") || row.contains("Complete")
            })
            .unwrap();
        assert!(
            first_result > 0 && rows[first_result - 1].trim().is_empty(),
            "results need a blank separator:\n{screen}"
        );
        assert!(
            first_result < 2 || !rows[first_result - 2].trim().is_empty(),
            "extra top spacing:
{screen}"
        );
        if queued {
            let queued_row = rows
                .iter()
                .position(|row| row.contains("Not started"))
                .unwrap();
            assert!(rows[queued_row - 1].trim().is_empty(), "{screen}");
            assert!(
                screen[..screen.find("Not started").unwrap()].contains("Paused"),
                "{screen}"
            );
            assert!(
                raw.contains("\x1b[2m○ Not started"),
                "queued status should be dim"
            );
            assert!(!screen.contains(&"gAAAAEncodedToken".repeat(12)));
        }
        assert_eq!(
            screen.matches("Paused").count(),
            if queued {
                1
            } else if mixed {
                2
            } else {
                3
            },
            "width {width}:\n{screen}"
        );
        assert!(
            !screen.contains("[="),
            "width {width}:\n{screen}\nRAWTAlL={:?}",
            &raw[raw.len().saturating_sub(2500)..]
        );
        assert!(
            !screen.contains(" blocks  ·  "),
            "stale heading:\n{screen}\nRAWTAlL={:?}",
            &raw[raw.len().saturating_sub(4000)..]
        );
        if !queued {
            let positions = [if mixed { "fast" } else { "one" }, "two", "three"]
                .map(|name| screen.find(&format!("©-{name}.bin")).unwrap());
            assert!(
                positions.windows(2).all(|pair| pair[0] < pair[1]),
                "input order changed:\n{screen}"
            );
        }
        assert_eq!(
            screen.matches("Not started").count(),
            if queued { 2 } else { 0 },
            "{screen}"
        );
        assert!(
            screen.lines().last().unwrap().ends_with("PROMPT"),
            "{screen}"
        );
        assert_eq!(
            screen.matches("Complete").count(),
            usize::from(mixed),
            "{screen}"
        );
        if queued {
            assert_eq!(
                ["one", "two", "three"]
                    .iter()
                    .filter(|name| root.path().join(format!("long-文件-©-{name}.bin")).exists())
                    .count(),
                1,
                "queued task started after Ctrl+C"
            );
        }
        for file in [if mixed { "fast" } else { "one" }, "two", "three"] {
            let path = root.path().join(format!("long-文件-©-{file}.bin"));
            if queued && !path.exists() {
                if file != "three" {
                    assert!(
                        screen
                            .contains(&format!("127.0.0.1:{port}/{file} — cancelled while queued")),
                        "{screen}"
                    );
                }
                continue;
            }
            if file == "fast" {
                assert!(!path.with_extension("bin.zing").exists());
            } else {
                assert!(std::fs::read(path.with_extension("bin.zing"))
                    .unwrap()
                    .starts_with(b"ZI"));
            }
            assert_eq!(&std::fs::read(path).unwrap()[..1024], &[b'Z'; 1024]);
        }
        if width == 100 {
            // Resume the stalled transfers and verify the entire file, not
            // just the presence of a control file after interruption.
            stall.store(false, Ordering::Relaxed);
            let resumed = Command::new(
                std::env::var_os("ZING_TEST_BINARY")
                    .unwrap_or_else(|| env!("CARGO_BIN_EXE_zing").into()),
            )
            .args(["--standalone", "--quiet", "--max-time", "10", "-W"])
            .arg(root.path())
            .args(["one", "two", "three"].map(|name| format!("http://127.0.0.1:{port}/{name}")))
            .env("ZING_CONFIG_DIR", root.path().join("config"))
            .output()
            .unwrap();
            assert!(
                resumed.status.success(),
                "{}",
                String::from_utf8_lossy(&resumed.stderr)
            );
            for name in ["one", "two", "three"] {
                let path = root.path().join(format!("long-文件-©-{name}.bin"));
                assert_eq!(std::fs::read(&path).unwrap(), vec![b'Z'; 1048576]);
                assert!(!path.with_extension("bin.zing").exists());
            }
        }
    }
    stop.store(true, Ordering::Relaxed);
    server.join().unwrap();
}

//! An explicit `-N` is a decision the user has already made, so it is applied
//! straight away.
//!
//! The regression: `-N 4` on a file below the 200 MiB automatic threshold used
//! to be ignored completely and the download ran on a single connection, while
//! `--help` promised "max parallel connections". Nothing caught it because the
//! unit tests cover the connection *formula* and no test ever ran a download
//! with the flag set.

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;

/// 4 MiB: small enough to be under the 200 MiB automatic threshold, large
/// enough that the per-chunk floor still permits a four-way split.
const BODY_LEN: usize = 4 * 1024 * 1024;

struct Counters {
    total: AtomicUsize,
    ranged: AtomicUsize,
    stop: AtomicBool,
}

impl Counters {
    fn new() -> Arc<Counters> {
        Arc::new(Counters {
            total: AtomicUsize::new(0),
            ranged: AtomicUsize::new(0),
            stop: AtomicBool::new(false),
        })
    }
}

/// Serve a range-capable body, counting how many requests carried a Range
/// header. That count is what tells an actual split from a single stream.
fn serve_rangeable(counters: Arc<Counters>) -> u16 {
    let body: &'static [u8] = Box::leak(vec![0x5Au8; BODY_LEN].into_boxed_slice());
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("addr").port();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            if counters.stop.load(Ordering::Relaxed) {
                return;
            }
            let Ok(stream) = stream else { continue };
            let Ok(clone) = stream.try_clone() else {
                continue;
            };
            let mut writer = stream;
            let mut reader = BufReader::new(clone);

            // Read the head so we see the Range header and do not reset on write.
            let mut head = String::new();
            loop {
                let mut line = String::new();
                match reader.read_line(&mut line) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {}
                }
                let blank = line == "\r\n" || line == "\n";
                head.push_str(&line);
                if blank {
                    break;
                }
            }
            counters.total.fetch_add(1, Ordering::Relaxed);

            let range = head.lines().find_map(|l| {
                let lower = l.to_ascii_lowercase();
                lower
                    .strip_prefix("range: bytes=")
                    .map(|r| r.trim().to_string())
            });

            let Some(spec) = range else {
                let _ = writer.write_all(
                    format!(
                        "HTTP/1.1 200 OK\r\nAccept-Ranges: bytes\r\nContent-Length: {}\r\n\
                         Connection: close\r\n\r\n",
                        BODY_LEN
                    )
                    .as_bytes(),
                );
                let _ = writer.write_all(body);
                let _ = writer.flush();
                continue;
            };
            // The probe itself asks for `bytes=0-65535`; that is not a download
            // segment, so it must not be counted as one.
            let is_probe = spec.split_whitespace().collect::<String>() == "0-65535";
            if !is_probe {
                counters.ranged.fetch_add(1, Ordering::Relaxed);
            }

            let mut parts = spec.splitn(2, '-');
            let start: usize = parts.next().unwrap_or("0").trim().parse().unwrap_or(0);
            let end: usize = parts
                .next()
                .unwrap_or("")
                .trim()
                .parse()
                .unwrap_or(BODY_LEN.saturating_sub(1))
                .min(BODY_LEN.saturating_sub(1));
            let end = end.max(start);
            let len = end - start + 1;

            let _ = writer.write_all(
                format!(
                    "HTTP/1.1 206 Partial Content\r\nAccept-Ranges: bytes\r\n\
                     Content-Range: bytes {start}-{end}/{}\r\nContent-Length: {len}\r\n\
                     Connection: close\r\n\r\n",
                    BODY_LEN
                )
                .as_bytes(),
            );
            let _ = writer.write_all(&body[start..=end]);
            let _ = writer.flush();
        }
    });
    port
}

fn zing(args: &[&str], config_dir: &std::path::Path) -> (i32, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_zing"))
        .env("XDG_CONFIG_HOME", config_dir)
        .env("APPDATA", config_dir)
        .env("RUST_LOG", "zing_core=debug")
        // End-game recovery can issue extra block requests on existing workers.
        // Count the initial split independently of that recovery policy.
        .args(["--standalone", "--no-end-game"])
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .expect("zing runs");
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

/// Run one download and report how many of the server's requests were ranged.
fn ranged_requests_for(extra: &[&str]) -> (usize, i32, String) {
    ranged_requests_with_config(extra, serde_json::json!({}))
}

fn ranged_requests_with_config(
    extra: &[&str],
    mut config: serde_json::Value,
) -> (usize, i32, String) {
    // End-game recovery can issue extra block requests on existing workers.
    // Count the initial split here, independently of that recovery policy.
    config["end_game"] = serde_json::json!(false);
    let counters = Counters::new();
    let port = serve_rangeable(Arc::clone(&counters));
    let dir = tempfile::tempdir().expect("tempdir");
    let config_dir = tempfile::tempdir().expect("config tempdir");
    let config_path = config_dir.path().join("zing").join("config.json");
    std::fs::create_dir_all(config_path.parent().unwrap()).unwrap();
    std::fs::write(config_path, serde_json::to_vec(&config).unwrap()).unwrap();
    let mut args: Vec<String> = vec![
        "-q".into(),
        "-W".into(),
        dir.path().to_str().unwrap().into(),
    ];
    args.extend(extra.iter().map(|s| s.to_string()));
    args.push(format!("http://127.0.0.1:{port}/payload"));

    let borrowed: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
    let (code, stderr) = zing(&borrowed, config_dir.path());
    counters.stop.store(true, Ordering::Relaxed);

    let downloaded = dir.path().join("payload");
    let ok = std::fs::read(&downloaded)
        .map(|b| b == vec![0x5A; BODY_LEN])
        .unwrap_or(false);
    assert!(ok, "download should complete with the right size: {stderr}");
    (counters.ranged.load(Ordering::Relaxed), code, stderr)
}

#[test]
fn an_explicit_connection_count_splits_a_small_file() {
    // This is the regression: below the 200 MiB threshold this used to report
    // one connection no matter what -N said.
    let (ranged, code, _) = ranged_requests_for(&["-N", "4"]);
    assert_eq!(code, 0);
    assert_eq!(
        ranged, 4,
        "-N 4 should issue four ranged requests, got {ranged}"
    );
}

#[test]
fn automatic_mode_still_uses_one_connection_below_the_threshold() {
    // The threshold must survive the fix: it exists so *automatic* selection
    // does not guess wrong on a small file.
    let (ranged, code, stderr) = ranged_requests_for(&[]);
    assert!(
        stderr.contains("4194304 bytes < 209715200 threshold"),
        "{stderr}"
    );
    assert_eq!(code, 0);
    assert_eq!(
        ranged, 1,
        "automatic mode should still stream a sub-threshold file, got {ranged}"
    );
}

#[test]
fn an_explicit_count_of_one_stays_single_stream() {
    let (ranged, code, _) = ranged_requests_for(&["-N", "1"]);
    assert_eq!(code, 0);
    assert_eq!(ranged, 1, "-N 1 should stream, got {ranged}");
}

#[test]
fn a_higher_explicit_count_produces_more_ranges() {
    let (ranged, code, _) = ranged_requests_for(&["-N", "8"]);
    assert_eq!(code, 0);
    assert_eq!(
        ranged, 8,
        "-N 8 should issue eight ranged requests, got {ranged}"
    );
}

// macOS resolves Application Support independently of XDG_CONFIG_HOME/APPDATA.
#[cfg(not(target_os = "macos"))]
#[test]
fn configured_small_file_threshold_is_measured_in_mib() {
    let (ranged, code, stderr) = ranged_requests_with_config(
        &[],
        serde_json::json!({"auto": {"single_connection_below_mib": 64}}),
    );
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(ranged, 1);
    assert!(
        stderr.contains("4194304 bytes < 67108864 threshold"),
        "{stderr}"
    );
}

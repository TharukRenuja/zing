use std::{
    io::{Read, Write},
    net::TcpListener,
    process::Command,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::Duration,
};
#[test]
fn redirected_results_are_plain_and_json_stdout_stays_machine_readable() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    listener.set_nonblocking(true).unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let stopping = stop.clone();
    let server = std::thread::spawn(move || {
        while !stopping.load(Ordering::Relaxed) {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    std::thread::spawn(move || {
                        let mut request = Vec::new();
                        let mut buf = [0; 1024];
                        while !request.windows(4).any(|w| w == b"\r\n\r\n") {
                            match stream.read(&mut buf) {
                                Ok(0) | Err(_) => return,
                                Ok(n) => request.extend_from_slice(&buf[..n]),
                            }
                        }
                        if stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 1024\r\nConnection: close\r\n\r\n").is_ok(){let _=stream.write_all(&[b'Z';1024]);}
                    });
                }
                Err(_) => std::thread::sleep(Duration::from_millis(5)),
            }
        }
    });
    for (name, flags) in [
        ("bar", vec![]),
        ("json", vec!["--progress", "json"]),
        ("none", vec!["--progress", "none"]),
        ("quiet", vec!["--quiet"]),
    ] {
        let root = tempfile::tempdir().unwrap();
        let config = root.path().join("config");
        std::fs::create_dir(&config).unwrap();
        std::fs::write(
            config.join("config.json"),
            r#"{"update_check_interval_days":null}"#,
        )
        .unwrap();
        let output = Command::new(
            std::env::var_os("ZING_TEST_BINARY")
                .unwrap_or_else(|| env!("CARGO_BIN_EXE_zing").into()),
        )
        .env("ZING_CONFIG_DIR", config)
        .env("NO_COLOR", "1")
        .env("CLICOLOR_FORCE", "1")
        .args(["--standalone", "-W"])
        .arg(root.path())
        .args(flags)
        .arg(format!("http://127.0.0.1:{port}/file.bin"))
        .output()
        .unwrap();
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{stderr}");
        assert!(stderr.contains("Complete"), "{name}: {stderr}");
        assert!(stderr.contains("1.00 KiB"), "{stderr}");
        assert!(stderr.contains("avg"));
        assert!(!stderr.contains('\x1b'));
        if name == "json" {
            assert!(!output.stdout.is_empty());
            for line in String::from_utf8(output.stdout).unwrap().lines() {
                serde_json::from_str::<serde_json::Value>(line).unwrap();
            }
        } else {
            assert!(output.stdout.is_empty(), "human status leaked to stdout");
        }
        assert_eq!(
            std::fs::read(root.path().join("file.bin")).unwrap(),
            [b'Z'; 1024]
        );
    }
    stop.store(true, Ordering::Relaxed);
    server.join().unwrap();
}

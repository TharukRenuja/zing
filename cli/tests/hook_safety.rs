//! A download's filename reaches a completion hook, and the filename is not
//! trustworthy.
//!
//! The server chooses it from a `Content-Disposition` header, which zing honours
//! by default, so a hostile host controls part of a string that used to be
//! pasted into `sh -c`. These tests cover the quoting directly and then the whole
//! path end to end, because "the helper is correct" is not the claim that
//! matters — "a hostile server cannot run a command" is.

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::process::{Command, Stdio};

fn zing(args: &[&str]) -> (i32, String) {
    let config_dir = tempfile::tempdir().expect("config directory");
    let out = Command::new(env!("CARGO_BIN_EXE_zing"))
        .env("ZING_CONFIG_DIR", config_dir.path())
        .env("RUST_LOG", "warn")
        .args(["--standalone"])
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

/// Quote a redirect destination for the POSIX shell used by completion hooks.
fn shell_path(path: &std::path::Path) -> String {
    zing_core::util::shell_quote(&path.to_string_lossy().replace('\\', "/"))
}

/// Serve a body whose `Content-Disposition` filename is `name`, so the test can
/// choose exactly what the engine will treat as the filename.
fn serve_named(body: &'static [u8], name: &str) -> u16 {
    let header = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\n\
         Content-Disposition: attachment; filename=\"{name}\"\r\n\
         Content-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let header: &'static str = Box::leak(header.into_boxed_str());
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("addr").port();
    std::thread::spawn(move || {
        for stream in listener.incoming().take(4) {
            let Ok(stream) = stream else { continue };
            let Ok(clone) = stream.try_clone() else {
                continue;
            };
            let mut writer = stream;
            let mut reader = BufReader::new(clone);
            let mut line = String::new();
            while reader.read_line(&mut line).unwrap_or(0) > 0 {
                if line == "\r\n" || line == "\n" {
                    break;
                }
                line.clear();
            }
            let _ = writer.write_all(header.as_bytes());
            let _ = writer.write_all(body);
            let _ = writer.flush();
        }
    });
    port
}

const BODY: &[u8] = b"payload";

/// A filename that tries to break out of the shell command it lands in.
///
/// The payload is `$(...)` rather than `;` because `sanitize_filename` already
/// replaces `/`, `>`, `|` and friends with `_` -- but it leaves `$`, `(`, `)`
/// and `;` alone, so command substitution is what actually reaches the hook
/// unquoted. A `;` or `>` payload would be mangled before the hook ever saw it,
/// which would make this test pass whether or not the fix existed.
///
/// The marker is a bare relative name for the same reason: a path with `/` in
/// it would be rewritten by the sanitiser and the injected `touch` would fail
/// on a missing directory, quietly passing. The hook runs with the working
/// directory of the test process, so the probe lands in the crate directory and
/// is removed afterwards.
const HOSTILE: &str = r"x$(touch zinghookpwned)";

/// Written by the injected `touch` if the filename reaches the shell unquoted.
const PROBE_MARKER: &str = "zinghookpwned";

#[test]
fn shell_quote_neutralises_shell_syntax() {
    // The unit under test, checked directly so a regression is obvious.
    assert_eq!(
        zing_core::util::shell_quote("plain.txt"),
        "'plain.txt'",
        "an ordinary name still reaches the shell as one word"
    );
    assert_eq!(
        zing_core::util::shell_quote("a;rm -rf ~"),
        "'a;rm -rf ~'",
        "a command separator must not escape the quotes"
    );
    assert_eq!(
        zing_core::util::shell_quote("it's"),
        r"'it'\''s'",
        "an embedded single quote is closed, escaped and reopened"
    );
    assert_eq!(
        zing_core::util::shell_quote("$(id)"),
        "'$(id)'",
        "command substitution must not expand"
    );
    assert_eq!(
        zing_core::util::shell_quote("`id`"),
        "'`id`'",
        "backtick substitution must not expand"
    );
}

#[test]
fn a_hostile_filename_cannot_run_a_command_through_a_hook() {
    // This is the vulnerability: a server picks the filename, the user has a
    // hook configured, and the two meet inside `sh -c`.
    let dir = tempfile::tempdir().expect("tempdir");
    let probe = std::path::Path::new(PROBE_MARKER);
    let _ = std::fs::remove_file(probe);

    let port = serve_named(BODY, HOSTILE);
    let hook_output = dir.path().join("hook-ran");
    let hook = format!("printf '%s' {{}} > {}", shell_path(&hook_output));
    let (code, stderr) = zing(&[
        "-q",
        "-W",
        dir.path().to_str().unwrap(),
        "--on-download-complete",
        &hook,
        &format!("http://127.0.0.1:{port}/payload"),
    ]);
    assert_eq!(code, 0, "the download itself should succeed: {stderr}");

    // The hook is awaited by zing. Check that it actually ran, so a missing
    // shell cannot make the injection test pass without exercising the hook.
    let recorded = std::fs::read_to_string(&hook_output)
        .unwrap_or_else(|e| panic!("hook did not run: {e}; stderr: {stderr}"));
    assert!(recorded.ends_with(HOSTILE), "{recorded:?}");
    let injected = probe.exists();
    let _ = std::fs::remove_file(probe);
    assert!(
        !injected,
        "a server-chosen filename executed a command through the hook"
    );
}

#[test]
fn the_hook_still_receives_the_path_as_an_argument() {
    // The fix must not quietly break the feature: a normal filename still
    // arrives, and ZING_DOWNLOAD_PATH is there for hooks that avoid `{}`.
    let port = serve_named(BODY, "normal-name.bin");
    let dir = tempfile::Builder::new()
        .prefix("zing hook test ")
        .tempdir()
        .expect("tempdir");
    let marker = dir.path().join("hook-ran");
    let shell_marker = shell_path(&marker);
    let (code, stderr) = zing(&[
        "-q",
        "-W",
        dir.path().to_str().unwrap(),
        "--on-download-complete",
        &format!("printf %s \"$ZING_DOWNLOAD_PATH\" > {shell_marker}"),
        &format!("http://127.0.0.1:{port}/payload"),
    ]);
    assert_eq!(code, 0, "stderr: {stderr}");
    let recorded = std::fs::read_to_string(&marker).unwrap_or_else(|e| {
        panic!("hook should have run and written the path: {e}; stderr: {stderr}")
    });
    assert!(
        recorded.trim_end().ends_with("normal-name.bin"),
        "ZING_DOWNLOAD_PATH should hold the filename, got {recorded:?}"
    );
}

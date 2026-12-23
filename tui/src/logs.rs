use std::collections::VecDeque;
use std::io;
use std::sync::{Arc, Mutex};

use tracing_subscriber::fmt::MakeWriter;

/// In-memory ring buffer of formatted log lines.
///
/// Used as the tracing writer while the TUI is active so downloader
/// warnings/errors are captured and shown in a panel instead of being
/// written to stderr (which would corrupt the alternate screen).
#[derive(Clone)]
pub struct LogBuffer {
    inner: Arc<Mutex<VecDeque<String>>>,
    max_lines: usize,
    secrets: Arc<Mutex<Vec<String>>>,
}

impl LogBuffer {
    pub fn new(max_lines: usize) -> Self {
        Self {
            inner: Arc::new(Mutex::new(VecDeque::new())),
            max_lines,
            secrets: Arc::new(Mutex::new(Vec::new())),
        }
    }

    pub fn hide_value(&self, value: &str) {
        if !value.is_empty() {
            self.secrets.lock().unwrap().push(value.into());
        }
    }
    fn sanitize(&self, line: &str) -> String {
        let mut line = line.to_owned();
        for secret in self.secrets.lock().unwrap().iter() {
            line = line.replace(secret, "[hidden]");
        }
        zing_core::presentation::redact_urls(&line)
    }

    /// Copy of the captured lines, oldest first.
    pub fn lines(&self) -> Vec<String> {
        self.inner.lock().unwrap().iter().cloned().collect()
    }

    pub fn len(&self) -> usize {
        self.inner.lock().unwrap().len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Append a line from the UI itself (e.g. input validation messages).
    pub fn push(&self, line: impl Into<String>) {
        let mut guard = self.inner.lock().unwrap();
        if guard.len() >= self.max_lines {
            guard.pop_front();
        }
        guard.push_back(self.sanitize(&line.into()));
    }
}

impl io::Write for LogBuffer {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let text = String::from_utf8_lossy(buf);
        let mut guard = self.inner.lock().unwrap();
        for line in text.split_inclusive('\n') {
            let trimmed = line.trim_end_matches(['\n', '\r']);
            if trimmed.is_empty() {
                continue;
            }
            if guard.len() >= self.max_lines {
                guard.pop_front();
            }
            guard.push_back(self.sanitize(trimmed));
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl<'w> MakeWriter<'w> for LogBuffer {
    type Writer = LogBuffer;

    fn make_writer(&'w self) -> Self::Writer {
        self.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn both_application_and_tracing_lines_hide_known_secrets_and_signed_urls() {
        let mut logs = LogBuffer::new(10);
        logs.hide_value("Bearer TOPSECRET");
        logs.push("INFO: Authorization: Bearer TOPSECRET");
        io::Write::write_all(
            &mut logs,
            b"WARN: https://user:password@example.com/path?token=SIGNED\n",
        )
        .unwrap();
        let text = logs.lines().join("\n");
        for secret in ["TOPSECRET", "password", "SIGNED"] {
            assert!(!text.contains(secret));
        }
        assert!(text.contains("example.com"));
    }
}

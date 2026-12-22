fn sanitize_filename(name: &str) -> String {
    let mut safe = String::with_capacity(name.len());
    for c in name.chars() {
        match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => safe.push('_'),
            c if c.is_control() => safe.push('_'),
            _ => safe.push(c),
        }
    }
    safe
}

pub fn from_url(url: &str) -> String {
    let after_host = if let Some(pos) = url.find("://") {
        let after_scheme = &url[pos + 3..];
        after_scheme
            .find('/')
            .map(|p| &after_scheme[p + 1..])
            .unwrap_or("")
    } else {
        url
    };

    let segment = after_host
        .split('/')
        .rfind(|s| !s.is_empty())
        .map(|s| s.split('?').next().unwrap_or(s))
        .unwrap_or("download");

    if segment.is_empty() || segment.contains("://") {
        "download".to_string()
    } else {
        sanitize_filename(&url_decode(segment))
    }
}

/// HeaderValue::to_str rejects raw non-ASCII bytes. Real download servers also
/// send UTF-8 filenames directly, or legacy Latin-1, rather than filename*.
pub(crate) fn decode_content_disposition(bytes: &[u8]) -> String {
    String::from_utf8(bytes.to_vec())
        .unwrap_or_else(|_| bytes.iter().map(|&b| char::from(b)).collect())
}

pub fn from_content_disposition(cd: &str) -> Option<String> {
    let mut basic = None;
    let mut extended = None;
    let mut start = 0;
    let mut quoted = false;
    let mut escaped = false;
    // Semicolons in a quoted filename are part of the filename.
    let mut parameters = Vec::new();
    for (i, c) in cd.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match c {
            '\\' if quoted => escaped = true,
            '"' => quoted = !quoted,
            ';' if !quoted => {
                parameters.push(&cd[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    parameters.push(&cd[start..]);
    for parameter in parameters {
        let Some((key, value)) = parameter.trim().split_once('=') else {
            continue;
        };
        let key = key.trim();
        if !key.eq_ignore_ascii_case("filename") && !key.eq_ignore_ascii_case("filename*") {
            continue;
        }
        let value = unquote(value.trim());
        let candidate = if key.eq_ignore_ascii_case("filename*") {
            decode_extended(&value)
        } else {
            Some(value)
        };
        let Some(name) = candidate
            .filter(|name| !name.trim().is_empty() && !matches!(name.as_str(), "." | ".."))
        else {
            continue;
        };
        if key.eq_ignore_ascii_case("filename*") {
            extended.get_or_insert(name);
        } else {
            basic.get_or_insert(name);
        }
    }
    extended.or(basic).map(|name| sanitize_filename(&name))
}

fn unquote(value: &str) -> String {
    if let Some(inner) = value.strip_prefix('"').and_then(|v| v.strip_suffix('"')) {
        let mut chars = inner.chars().peekable();
        let mut result = String::new();
        while let Some(c) = chars.next() {
            if c == '\\' && matches!(chars.peek(), Some('"' | '\\')) {
                result.push(chars.next().unwrap());
            } else {
                result.push(c);
            }
        }
        result
    } else {
        value.trim_matches('\'').to_owned()
    }
}

fn decode_extended(value: &str) -> Option<String> {
    let mut parts = value.splitn(3, '\'');
    let charset = parts.next()?;
    let _language = parts.next()?;
    let encoded = parts.next()?.as_bytes();
    let mut bytes = Vec::with_capacity(encoded.len());
    let mut i = 0;
    while i < encoded.len() {
        if encoded[i] == b'%' {
            let hex = std::str::from_utf8(encoded.get(i + 1..i + 3)?).ok()?;
            bytes.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            bytes.push(encoded[i]);
            i += 1;
        }
    }
    if charset.eq_ignore_ascii_case("utf-8") {
        String::from_utf8(bytes).ok()
    } else if charset.eq_ignore_ascii_case("iso-8859-1") {
        Some(bytes.into_iter().map(char::from).collect())
    } else {
        None
    }
}

fn url_decode(s: &str) -> String {
    let mut bytes = Vec::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '%' {
            let hex: String = chars.by_ref().take(2).collect();
            if let Ok(byte) = u8::from_str_radix(&hex, 16) {
                bytes.push(byte);
            } else {
                bytes.push(b'%');
                bytes.extend_from_slice(hex.as_bytes());
            }
        } else if c.len_utf8() == 1 {
            bytes.push(c as u8);
        } else {
            let mut buf = [0u8; 4];
            let n = c.encode_utf8(&mut buf).len();
            bytes.extend_from_slice(&buf[..n]);
        }
    }
    match String::from_utf8(bytes) {
        Ok(s) => s,
        Err(e) => String::from_utf8_lossy(e.as_bytes()).to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_from_url_basic() {
        assert_eq!(from_url("https://example.com/file.zip"), "file.zip");
    }

    #[test]
    fn test_from_url_with_query() {
        assert_eq!(
            from_url("https://example.com/file.zip?download=1"),
            "file.zip"
        );
    }

    #[test]
    fn test_from_url_no_path() {
        assert_eq!(from_url("https://example.com/"), "download");
    }

    #[test]
    fn test_content_disposition() {
        assert_eq!(
            from_content_disposition(r#"attachment; filename="myfile.zip""#),
            Some("myfile.zip".to_string())
        );
    }

    #[test]
    fn test_content_disposition_utf8() {
        assert_eq!(
            from_content_disposition("attachment; filename*=UTF-8''%E4%B8%AD%E6%96%87.txt"),
            Some("中文.txt".to_string())
        );
    }

    #[test]
    fn test_url_decode() {
        assert_eq!(url_decode("%E4%B8%AD%E6%96%87.txt"), "中文.txt");
        assert_eq!(url_decode("hello%20world"), "hello world");
    }

    #[test]
    fn test_sanitize_path_traversal() {
        assert_eq!(
            from_content_disposition(r#"filename="../../etc/passwd""#),
            Some(".._.._etc_passwd".to_string())
        );
        assert_eq!(
            from_content_disposition(r#"filename="..\..\windows\system32""#),
            Some(".._.._windows_system32".to_string())
        );
    }

    #[test]
    fn test_sanitize_url_with_path_traversal() {
        let name = from_url("http://example.com/../../../malicious.sh");
        assert!(!name.contains('/'));
        assert!(!name.contains(".."));
    }

    #[test]
    fn test_sanitize_invalid_chars() {
        let name = from_content_disposition(r#"filename="file:*.txt""#);
        assert_eq!(name, Some("file__.txt".to_string()));
    }
}

#[cfg(test)]
mod unicode_header_tests {
    use super::*;
    #[test]
    fn raw_utf8_and_legacy_latin1_keep_the_filename() {
        for raw in [
            b"attachment; filename=\"notes \xc2\xa9.pdf\"".as_slice(),
            b"attachment; filename=\"notes \xa9.pdf\"".as_slice(),
        ] {
            assert_eq!(
                from_content_disposition(&decode_content_disposition(raw)).as_deref(),
                Some("notes ©.pdf")
            );
        }
    }
    #[test]
    fn encoded_name_wins_over_ascii_fallback_in_either_order() {
        for header in [
            "attachment; filename=fallback.pdf; FILENAME*=utf-8'en'%E4%B8%AD%E6%96%87.pdf",
            "attachment; filename*=UTF-8''%E4%B8%AD%E6%96%87.pdf; filename=fallback.pdf",
        ] {
            assert_eq!(
                from_content_disposition(header).as_deref(),
                Some("中文.pdf")
            );
        }
    }
    #[test]
    fn invalid_encoded_name_uses_basic_name() {
        for encoded in ["UTF-8''%FF.pdf", "UTF-8''bad%ZZ.pdf", "unknown''name.pdf"] {
            assert_eq!(
                from_content_disposition(&format!(
                    "attachment; filename=safe.pdf; filename*={encoded}"
                ))
                .as_deref(),
                Some("safe.pdf")
            );
        }
        assert_eq!(
            from_content_disposition("attachment; filename*=ISO-8859-1''caf%E9.pdf").as_deref(),
            Some("café.pdf")
        );
    }
    #[test]
    fn quoted_semicolons_case_and_whitespace_are_supported() {
        assert_eq!(
            from_content_disposition("attachment; FILENAME = \"a;b ©.pdf\"").as_deref(),
            Some("a;b ©.pdf")
        );
    }
    #[test]
    fn unsafe_names_remain_sanitized() {
        assert_eq!(
            from_content_disposition("attachment; filename*=UTF-8''..%2F..%2Fname%0A.pdf")
                .as_deref(),
            Some(".._.._name_.pdf")
        );
        assert!(from_content_disposition("attachment; filename=..").is_none());
    }
}

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use zing_core::{connection::ConnectionPool, filename, http_method::HttpMethod, probe};

async fn profile(header: &[u8], truncated_body: bool) -> probe::ServerProfile {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/opaque-token", listener.local_addr().unwrap());
    let header = header.to_vec();
    let server = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut request = Vec::new();
        let mut buf = [0; 1024];
        while !request.windows(4).any(|w| w == b"\r\n\r\n") {
            let n = stream.read(&mut buf).await.unwrap();
            if n == 0 {
                return;
            }
            request.extend_from_slice(&buf[..n]);
        }
        stream.write_all(b"HTTP/1.1 206 Partial Content\r\nContent-Length: 64\r\nContent-Range: bytes 0-63/128\r\nContent-Disposition: ").await.unwrap();
        stream.write_all(&header).await.unwrap();
        stream
            .write_all(b"\r\nConnection: close\r\n\r\n")
            .await
            .unwrap();
        stream
            .write_all(&vec![b'Z'; if truncated_body { 1 } else { 64 }])
            .await
            .unwrap();
    });
    let pool = ConnectionPool::new(false, None, 30, 300, None, None, None, None, &[]);
    let result = probe::probe(&pool, &url, Some(1), &HttpMethod::get(), None).await;
    server.await.unwrap();
    result
}

#[tokio::test]
async fn probe_keeps_unicode_and_encoded_filename_headers() {
    for (header, expected) in [
        (
            b"attachment; filename=\"notes \xc2\xa9.pdf\"".as_slice(),
            "notes ©.pdf",
        ),
        (
            b"attachment; filename=\"notes \xa9.pdf\"".as_slice(),
            "notes ©.pdf",
        ),
        (
            b"attachment; filename=fallback.pdf; filename*=UTF-8'en'%E4%B8%AD%E6%96%87.pdf"
                .as_slice(),
            "中文.pdf",
        ),
    ] {
        let profile = profile(header, false).await;
        let name =
            filename::from_content_disposition(profile.content_disposition.as_deref().unwrap());
        assert_eq!(name.as_deref(), Some(expected));
    }
}

#[tokio::test]
async fn interrupted_probe_body_does_not_discard_received_filename_or_size() {
    let profile = profile(b"attachment; filename=\"notes \xc2\xa9.pdf\"", true).await;
    assert_eq!(profile.total_size, Some(128));
    assert_eq!(
        filename::from_content_disposition(profile.content_disposition.as_deref().unwrap())
            .as_deref(),
        Some("notes ©.pdf")
    );
    assert!(profile.bandwidth_estimate.is_none());
}

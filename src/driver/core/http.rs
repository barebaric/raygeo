//! Minimal HTTP/1.1 client for device APIs.
//!
//! Hand-rolled so the crate stays free of an HTTP client dependency:
//! the APIs this module serves are small and fixed (short GET/POST
//! replies and a multipart upload endpoint).  Requests are sent with
//! `Connection: close`, but the response is completed on its framing
//! (`Content-Length` or `Transfer-Encoding: chunked`) instead of
//! waiting for the peer to close.  Embedded device APIs commonly keep
//! the socket open for keep-alive clients even when the request asks
//! for `close`, and a client that waits for EOF then discards a
//! complete response and times out.  Responses without either framing
//! header are still read to EOF.
//!
//! Dialing goes through [`crate::driver::core::connector::dial`]: on native
//! hosts a plain TCP connection, or the connector the embedding
//! application installed — so this module and every session built on
//! it compile and run on all targets, including wasm.  The exchange
//! itself is generic over the byte stream
//! ([`request_on_stream`]).

use std::time::Duration;

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

use crate::driver::core::driver::DriverError;

/// A parsed HTTP response.
#[derive(Debug)]
pub struct HttpResponse {
    pub status: u16,
    pub body: Vec<u8>,
}

impl HttpResponse {
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
}

/// Perform a GET request.
pub async fn get(
    host: &str,
    port: u16,
    path: &str,
    timeout: Duration,
) -> Result<HttpResponse, DriverError> {
    get_with_headers(host, port, path, &[], timeout).await
}

/// Perform a GET request with extra request headers.
pub async fn get_with_headers(
    host: &str,
    port: u16,
    path: &str,
    extra_headers: &[(&str, &str)],
    timeout: Duration,
) -> Result<HttpResponse, DriverError> {
    request(host, port, "GET", path, None, extra_headers, timeout).await
}

/// Perform a POST request with a plain-text body.
pub async fn post(
    host: &str,
    port: u16,
    path: &str,
    content_type: &str,
    body: &[u8],
    timeout: Duration,
) -> Result<HttpResponse, DriverError> {
    post_with_headers(host, port, path, content_type, body, &[], timeout).await
}

/// Perform a POST request with extra request headers.
#[allow(clippy::too_many_arguments)]
pub async fn post_with_headers(
    host: &str,
    port: u16,
    path: &str,
    content_type: &str,
    body: &[u8],
    extra_headers: &[(&str, &str)],
    timeout: Duration,
) -> Result<HttpResponse, DriverError> {
    request(
        host,
        port,
        "POST",
        path,
        Some((content_type, body)),
        extra_headers,
        timeout,
    )
    .await
}

/// Perform a POST request with a `multipart/form-data` body carrying
/// a single file field.
pub async fn post_multipart(
    host: &str,
    port: u16,
    path: &str,
    field: &str,
    filename: &str,
    file: &[u8],
    timeout: Duration,
) -> Result<HttpResponse, DriverError> {
    post_multipart_fields(
        host,
        port,
        path,
        field,
        filename,
        file,
        &[],
        &[],
        timeout,
    )
    .await
}

/// Perform a POST request with a `multipart/form-data` body carrying
/// a single file field plus plain value fields and extra request
/// headers.
#[allow(clippy::too_many_arguments)]
pub async fn post_multipart_fields(
    host: &str,
    port: u16,
    path: &str,
    field: &str,
    filename: &str,
    file: &[u8],
    fields: &[(&str, &str)],
    extra_headers: &[(&str, &str)],
    timeout: Duration,
) -> Result<HttpResponse, DriverError> {
    let boundary = multipart_boundary();
    let mut body = Vec::with_capacity(file.len() + 256);
    body.extend_from_slice(
        format!(
            "--{b}\r\n\
             Content-Disposition: form-data; name=\"{field}\"; \
             filename=\"{filename}\"\r\n\
             Content-Type: text/plain\r\n\
             \r\n",
            b = boundary,
            field = field,
            filename = filename,
        )
        .as_bytes(),
    );
    body.extend_from_slice(file);
    for (name, value) in fields {
        body.extend_from_slice(
            format!(
                "\r\n--{b}\r\n\
                 Content-Disposition: form-data; name=\"{name}\"\r\n\
                 \r\n{value}",
                b = boundary,
                name = name,
                value = value,
            )
            .as_bytes(),
        );
    }
    body.extend_from_slice(format!("\r\n--{b}--\r\n", b = boundary).as_bytes());
    let content_type = format!("multipart/form-data; boundary={boundary}");
    request(
        host,
        port,
        "POST",
        path,
        Some((&content_type, &body)),
        extra_headers,
        timeout,
    )
    .await
}

/// A multipart boundary tag unique per process invocation.
pub(crate) fn multipart_boundary() -> String {
    format!(
        "raydriver{}-{}",
        std::process::id(),
        REQUEST_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
    )
}

static REQUEST_COUNTER: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);

async fn request(
    host: &str,
    port: u16,
    method: &str,
    path: &str,
    body: Option<(&str, &[u8])>,
    extra_headers: &[(&str, &str)],
    timeout: Duration,
) -> Result<HttpResponse, DriverError> {
    let endpoint = format!("{host}:{port}");
    // The two phases time out separately so the caller can tell an
    // unreachable device from a device that accepts the connection
    // but never answers.
    let stream = tokio::time::timeout(
        timeout,
        crate::driver::core::connector::dial(host, port),
    )
    .await
    .map_err(|_| {
        DriverError::Timeout(format!("timed out connecting to {endpoint}"))
    })?
    .map_err(|e| DriverError::Connection(format!("{endpoint}: {e}")))?;

    tokio::time::timeout(
        timeout,
        exchange(stream, &endpoint, method, path, body, extra_headers),
    )
    .await
    .map_err(|_| {
        DriverError::Timeout(format!(
            "no response from {endpoint} within {:.1}s",
            timeout.as_secs_f64()
        ))
    })?
    .map_err(|e| DriverError::Connection(format!("{endpoint}: {e}")))
}

/// Run a single HTTP exchange over an existing byte stream.
///
/// *host* is used verbatim as the `Host` header (append `:port` if
/// the endpoint is not on the default port).  The request is written
/// with `Connection: close` semantics and the response is read to
/// EOF, so the stream is consumed afterwards.
pub async fn request_on_stream<S: AsyncRead + AsyncWrite + Unpin>(
    stream: S,
    host: &str,
    method: &str,
    path: &str,
    body: Option<(&str, &[u8])>,
    extra_headers: &[(&str, &str)],
) -> Result<HttpResponse, DriverError> {
    exchange(stream, host, method, path, body, extra_headers)
        .await
        .map_err(|e| DriverError::Connection(e.to_string()))
}

async fn exchange<S: AsyncRead + AsyncWrite + Unpin>(
    mut stream: S,
    host_header: &str,
    method: &str,
    path: &str,
    body: Option<(&str, &[u8])>,
    extra_headers: &[(&str, &str)],
) -> Result<HttpResponse, std::io::Error> {
    let mut req = format!("{method} {path} HTTP/1.1\r\n");
    req.push_str(&format!("Host: {host_header}\r\n"));
    req.push_str("Accept: */*\r\n");
    req.push_str("Connection: close\r\n");
    for (name, value) in extra_headers {
        req.push_str(&format!("{name}: {value}\r\n"));
    }
    match body {
        Some((content_type, payload)) => {
            req.push_str(&format!("Content-Type: {content_type}\r\n"));
            req.push_str(&format!("Content-Length: {}\r\n", payload.len()));
        }
        None => {
            req.push_str("Content-Length: 0\r\n");
        }
    }
    req.push_str("\r\n");
    stream.write_all(req.as_bytes()).await?;
    if let Some((_, payload)) = body {
        stream.write_all(payload).await?;
    }
    stream.flush().await?;

    read_response(stream).await
}

/// Read one HTTP response, stopping as soon as its framing says the
/// body is complete.
///
/// A server that keeps the connection open after a complete response
/// (keep-alive) must not stall the caller, so `Content-Length` and
/// chunked bodies terminate the read without waiting for EOF.
async fn read_response<S: AsyncRead + Unpin>(
    mut stream: S,
) -> Result<HttpResponse, std::io::Error> {
    let mut raw = Vec::with_capacity(512);
    let mut chunk = [0u8; 1024];
    let header_end = loop {
        if let Some(end) = find_header_end(&raw) {
            break end;
        }
        if raw.len() > MAX_HEADER_BYTES {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "HTTP response headers exceed the size limit",
            ));
        }
        let read = stream.read(&mut chunk).await?;
        if read == 0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "connection closed before the HTTP response headers",
            ));
        }
        raw.extend_from_slice(&chunk[..read]);
    };

    let head = parse_head(&raw[..header_end])?;
    let mut body = raw.split_off(header_end);

    if head.chunked {
        body = read_chunked_body(&mut stream, body).await?;
    } else if let Some(length) = head.content_length {
        while body.len() < length {
            let read = stream.read(&mut chunk).await?;
            if read == 0 {
                // Some embedded firmware declares a length larger
                // than the body it sends; keep what arrived rather
                // than discarding an otherwise usable response.
                break;
            }
            body.extend_from_slice(&chunk[..read]);
        }
        body.truncate(length);
    } else {
        loop {
            let read = stream.read(&mut chunk).await?;
            if read == 0 {
                break;
            }
            body.extend_from_slice(&chunk[..read]);
        }
    }

    Ok(HttpResponse {
        status: head.status,
        body,
    })
}

/// Guard against a peer that never sends a header terminator.
const MAX_HEADER_BYTES: usize = 64 * 1024;

/// The framing-relevant parts of a response head.
struct Head {
    status: u16,
    content_length: Option<usize>,
    chunked: bool,
}

/// Parse the status line and the headers that determine the body
/// framing.
fn parse_head(header_bytes: &[u8]) -> Result<Head, std::io::Error> {
    let headers = String::from_utf8_lossy(header_bytes);
    let mut lines = headers.split("\r\n");
    let status_line = lines.next().unwrap_or_default();
    let status = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|code| code.parse::<u16>().ok())
        .ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("malformed HTTP status line: {status_line:?}"),
            )
        })?;

    let mut content_length: Option<usize> = None;
    let mut chunked = false;
    for line in lines {
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        let name = name.trim().to_ascii_uppercase();
        let value = value.trim();
        match name.as_str() {
            "CONTENT-LENGTH" => {
                content_length = value.parse::<usize>().ok();
            }
            "TRANSFER-ENCODING" => {
                chunked = value.to_ascii_lowercase().contains("chunked");
            }
            _ => {}
        }
    }

    Ok(Head {
        status,
        content_length,
        chunked,
    })
}

/// Read and decode a chunked body until the terminating zero-sized
/// chunk arrives.  Trailers are ignored: the connection is not reused.
async fn read_chunked_body<S: AsyncRead + Unpin>(
    stream: &mut S,
    mut raw: Vec<u8>,
) -> Result<Vec<u8>, std::io::Error> {
    let mut chunk = [0u8; 1024];
    loop {
        if let Some(decoded) = try_decode_chunked(&raw)? {
            return Ok(decoded);
        }
        let read = stream.read(&mut chunk).await?;
        if read == 0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::UnexpectedEof,
                "connection closed inside a chunked HTTP body",
            ));
        }
        raw.extend_from_slice(&chunk[..read]);
    }
}

/// Decode *raw* if it holds a complete chunked body, and return
/// ``None`` while more bytes are needed.
fn try_decode_chunked(
    mut raw: &[u8],
) -> Result<Option<Vec<u8>>, std::io::Error> {
    let mut out = Vec::new();
    loop {
        let Some(line_end) = find_crlf(raw) else {
            return Ok(None);
        };
        let size_line = String::from_utf8_lossy(&raw[..line_end]);
        let size_str = size_line.split(';').next().unwrap_or("").trim();
        let size = usize::from_str_radix(size_str, 16).map_err(|_| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("malformed chunk size: {size_str:?}"),
            )
        })?;
        raw = &raw[line_end + 2..];
        if size == 0 {
            return Ok(Some(out));
        }
        if raw.len() < size + 2 {
            return Ok(None);
        }
        out.extend_from_slice(&raw[..size]);
        if &raw[size..size + 2] != b"\r\n" {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "malformed chunk: missing CRLF after the data",
            ));
        }
        raw = &raw[size + 2..];
    }
}

/// The number of bytes up to and including the `\r\n\r\n` header
/// terminator.
fn find_header_end(raw: &[u8]) -> Option<usize> {
    raw.windows(4).position(|w| w == b"\r\n\r\n").map(|i| i + 4)
}

fn find_crlf(raw: &[u8]) -> Option<usize> {
    raw.windows(2).position(|w| w == b"\r\n")
}

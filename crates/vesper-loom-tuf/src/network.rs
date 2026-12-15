//! Bounded live HTTP/1.1 network TUF client.
//!
//! Fetches TUF metadata (`<n>.root.json`, `timestamp.json`, `snapshot.json`,
//! `targets.json`) and the requested target artifact over TCP with explicit
//! connect/read timeouts and hard byte ceilings, stages them into an isolated
//! temporary directory, and delegates full cryptographic and rollback
//! verification to [`crate::verify_target_attempt`].

/// Opt-in Vesper staging client. Verification and checkpoint ownership
/// are shared with the default client.
pub mod vesper;

use crate::{Checkpoint, Limits, LocalRequest, TufError, VerificationAttempt};
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::{SocketAddr, TcpStream, ToSocketAddrs},
    path::Path,
    time::Duration,
};
use tempfile::TempDir;
use url::Url;

const DEFAULT_HTTP_PORT: u16 = 80;
const HTTP_STATUS_OK: u16 = 200;
const HTTP_STATUS_NOT_FOUND: u16 = 404;
const MAX_HEADER_BYTES: usize = 16 * 1024;
const MAX_HEADER_LINES: usize = 128;
const READ_CHUNK_BYTES: usize = 8 * 1024;
const HTTP_SCHEME: &str = "http";
const HEADER_CONTENT_LENGTH: &str = "content-length";
const HEADER_TRANSFER_ENCODING: &str = "transfer-encoding";
const ENCODING_CHUNKED: &str = "chunked";
const INITIAL_ROOT_ROTATION_VERSION: u64 = 2;

/// Request parameters for fetching and verifying a TUF target over live HTTP/1.1.
#[derive(Debug, Clone)]
pub struct NetworkRequest {
    pub repository_id: String,
    pub bootstrap_root: Vec<u8>,
    pub metadata_base_url: Url,
    pub targets_base_url: Url,
    pub target_name: String,
    pub previous: Option<Checkpoint>,
    pub limits: Limits,
    pub connect_timeout: Duration,
    pub read_timeout: Duration,
}

/// Fetches TUF metadata and target bytes from live HTTP/1.1 endpoints into a
/// temporary staging directory, then uses the same verifier as [`crate::verify_target_attempt`].
pub async fn verify_network_target(request: NetworkRequest) -> VerificationAttempt {
    let staged = stage_network_repository(&request);
    verify_staged(request, staged).await
}

async fn verify_staged(
    request: NetworkRequest,
    staged: Result<StagedRepository, TufError>,
) -> VerificationAttempt {
    let staged = match staged {
        Ok(staged) => staged,
        Err(error) => {
            return VerificationAttempt {
                checkpoint: request.previous,
                result: Err(error),
            };
        }
    };
    let local = LocalRequest {
        repository_id: request.repository_id,
        bootstrap_root: request.bootstrap_root,
        metadata_dir: staged.metadata_dir.clone(),
        targets_dir: staged.targets_dir.clone(),
        target_name: request.target_name,
        previous: request.previous,
        limits: request.limits,
    };
    crate::verify_staged_target(local, None, staged.deferred).await
}

struct StagedRepository {
    _dir: TempDir,
    metadata_dir: std::path::PathBuf,
    targets_dir: std::path::PathBuf,
    deferred: Option<vesper::ConsistentTarget>,
}

fn stage_network_repository(request: &NetworkRequest) -> Result<StagedRepository, TufError> {
    validate_base_url(&request.metadata_base_url)?;
    validate_base_url(&request.targets_base_url)?;
    validate_relative_path(&request.target_name)?;

    let dir = TempDir::new().map_err(|e| TufError(format!("create staging dir: {e}")))?;
    let metadata_dir = dir.path().join("metadata");
    let targets_dir = dir.path().join("targets");
    fs::create_dir_all(&metadata_dir).map_err(|e| TufError(format!("create metadata dir: {e}")))?;
    fs::create_dir_all(&targets_dir).map_err(|e| TufError(format!("create targets dir: {e}")))?;

    // Fetch rotated root metadata (<n>.root.json) until the first 404 or limit.
    let mut fetched_total: u64 = 0;
    for offset in 0..request.limits.root_updates {
        let version = INITIAL_ROOT_ROTATION_VERSION + (offset as u64);
        let name = format!("{version}.root.json");
        let url = join_url(&request.metadata_base_url, &name)?;
        match http_get_bounded(
            &url,
            request.limits.metadata_file_bytes,
            request.connect_timeout,
            request.read_timeout,
        )? {
            Some(bytes) => {
                fetched_total = fetched_total.saturating_add(bytes.len() as u64);
                if fetched_total > request.limits.metadata_total_bytes {
                    return Err(TufError("metadata total byte limit exceeded".into()));
                }
                write_staged_file(&metadata_dir, &name, &bytes)?;
            }
            None => break,
        }
    }

    // Fetch core TUF roles: timestamp, snapshot, targets.
    for role_file in ["timestamp.json", "snapshot.json", "targets.json"] {
        let url = join_url(&request.metadata_base_url, role_file)?;
        let bytes = http_get_bounded(
            &url,
            request.limits.metadata_file_bytes,
            request.connect_timeout,
            request.read_timeout,
        )?
        .ok_or_else(|| TufError(format!("missing required TUF metadata: {role_file}")))?;
        fetched_total = fetched_total.saturating_add(bytes.len() as u64);
        if fetched_total > request.limits.metadata_total_bytes {
            return Err(TufError("metadata total byte limit exceeded".into()));
        }
        write_staged_file(&metadata_dir, role_file, &bytes)?;
    }

    // Fetch the requested target artifact.
    let target_url = join_url(&request.targets_base_url, &request.target_name)?;
    let target_bytes = http_get_bounded(
        &target_url,
        request.limits.target_bytes,
        request.connect_timeout,
        request.read_timeout,
    )?
    .ok_or_else(|| TufError(format!("target not found: {}", request.target_name)))?;
    write_staged_file(&targets_dir, &request.target_name, &target_bytes)?;

    Ok(StagedRepository {
        _dir: dir,
        metadata_dir,
        targets_dir,
        deferred: None,
    })
}

fn write_staged_file(root: &Path, relative: &str, bytes: &[u8]) -> Result<(), TufError> {
    let dest = root.join(relative);
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).map_err(|e| TufError(format!("create parent dir: {e}")))?;
    }
    fs::write(&dest, bytes).map_err(|e| TufError(format!("write staged file: {e}")))
}

fn validate_base_url(url: &Url) -> Result<(), TufError> {
    if url.scheme() != HTTP_SCHEME {
        return Err(TufError(format!(
            "unsupported TUF transport scheme: {}",
            url.scheme()
        )));
    }
    if url.host_str().is_none() {
        return Err(TufError("TUF URL missing host".into()));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(TufError("TUF URL must not contain credentials".into()));
    }
    if url.query().is_some() || url.fragment().is_some() {
        return Err(TufError(
            "TUF base URL must not contain query or fragment".into(),
        ));
    }
    Ok(())
}

fn validate_relative_path(path: &str) -> Result<(), TufError> {
    if path.is_empty() || path.starts_with('/') || path.contains('\\') {
        return Err(TufError(format!("invalid relative TUF path: {path}")));
    }
    for segment in path.split('/') {
        if segment.is_empty() || segment == "." || segment == ".." {
            return Err(TufError(format!(
                "invalid path segment in TUF path: {path}"
            )));
        }
    }
    Ok(())
}

fn join_url(base: &Url, relative: &str) -> Result<Url, TufError> {
    let mut normalized = base.clone();
    if !normalized.path().ends_with('/') {
        let with_slash = format!("{}/", normalized.path());
        normalized.set_path(&with_slash);
    }
    normalized
        .join(relative)
        .map_err(|e| TufError(format!("join TUF URL: {e}")))
}

fn connect(
    url: &Url,
    connect_timeout: Duration,
    read_timeout: Duration,
) -> Result<(TcpStream, &str, u16), TufError> {
    validate_base_url(url)?;
    let host = url
        .host_str()
        .ok_or_else(|| TufError("TUF URL missing host".into()))?;
    let port = url.port().unwrap_or(DEFAULT_HTTP_PORT);
    let addr: SocketAddr = (host, port)
        .to_socket_addrs()
        .map_err(|e| TufError(format!("resolve {host}:{port}: {e}")))?
        .next()
        .ok_or_else(|| TufError(format!("no socket address for {host}:{port}")))?;

    let stream = TcpStream::connect_timeout(&addr, connect_timeout)
        .map_err(|e| TufError(format!("connect {addr}: {e}")))?;
    stream
        .set_read_timeout(Some(read_timeout))
        .map_err(|e| TufError(format!("set read timeout: {e}")))?;
    stream
        .set_write_timeout(Some(read_timeout))
        .map_err(|e| TufError(format!("set write timeout: {e}")))?;

    Ok((stream, host, port))
}

/// Performs a single bounded HTTP/1.1 `GET` request.
///
/// Returns `Ok(Some(body))` on `200 OK`, `Ok(None)` on `404 Not Found`, and
/// `Err` on any other status, malformed response, timeout, or byte-limit
/// violation.
pub fn http_get_bounded(
    url: &Url,
    max_bytes: u64,
    connect_timeout: Duration,
    read_timeout: Duration,
) -> Result<Option<Vec<u8>>, TufError> {
    let (mut stream, host, port) = connect(url, connect_timeout, read_timeout)?;
    let request_target = url.path();
    let request_text = format!(
        "GET {request_target} HTTP/1.1\r\nHost: {host}:{port}\r\nConnection: close\r\nUser-Agent: vesper-loom-tuf/0.1\r\n\r\n"
    );
    stream
        .write_all(request_text.as_bytes())
        .map_err(|e| TufError(format!("write HTTP request: {e}")))?;

    let mut reader = BufReader::new(stream);
    let mut status_line = String::new();
    let status_bytes = reader
        .read_line(&mut status_line)
        .map_err(|e| TufError(format!("read HTTP status line: {e}")))?;
    if status_bytes == 0 || status_bytes > MAX_HEADER_BYTES {
        return Err(TufError("invalid or empty HTTP status line".into()));
    }
    let status = parse_status_code(&status_line)?;
    if status == HTTP_STATUS_NOT_FOUND {
        return Ok(None);
    }
    if status != HTTP_STATUS_OK {
        return Err(TufError(format!(
            "unexpected HTTP status {status} for {url}"
        )));
    }

    let mut content_length: Option<u64> = None;
    let mut chunked = false;
    let mut total_header_bytes = status_bytes;
    let mut header_count = 0usize;
    loop {
        let mut line = String::new();
        let n = reader
            .read_line(&mut line)
            .map_err(|e| TufError(format!("read HTTP header: {e}")))?;
        if n == 0 {
            return Err(TufError("unexpected EOF in HTTP headers".into()));
        }
        total_header_bytes = total_header_bytes.saturating_add(n);
        header_count += 1;
        if total_header_bytes > MAX_HEADER_BYTES || header_count > MAX_HEADER_LINES {
            return Err(TufError("HTTP response headers exceed limit".into()));
        }
        if line == "\r\n" || line == "\n" {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            let lower = name.trim().to_ascii_lowercase();
            let val = value.trim();
            if lower == HEADER_CONTENT_LENGTH {
                let parsed = val
                    .parse::<u64>()
                    .map_err(|_| TufError("invalid Content-Length header".into()))?;
                content_length = Some(parsed);
            } else if lower == HEADER_TRANSFER_ENCODING
                && val.to_ascii_lowercase().contains(ENCODING_CHUNKED)
            {
                chunked = true;
            }
        }
    }

    if chunked {
        return read_chunked_body(&mut reader, max_bytes).map(Some);
    }
    if let Some(len) = content_length {
        if len > max_bytes {
            return Err(TufError(format!(
                "HTTP response Content-Length {len} exceeds limit {max_bytes}"
            )));
        }
        let mut body = vec![0u8; len as usize];
        reader
            .read_exact(&mut body)
            .map_err(|e| TufError(format!("read HTTP body: {e}")))?;
        return Ok(Some(body));
    }
    read_bounded_eof(&mut reader, max_bytes).map(Some)
}

fn parse_status_code(line: &str) -> Result<u16, TufError> {
    let mut parts = line.split_whitespace();
    let version = parts
        .next()
        .ok_or_else(|| TufError("missing HTTP version".into()))?;
    if !version.starts_with("HTTP/1.") {
        return Err(TufError(format!("unsupported HTTP version: {version}")));
    }
    let code = parts
        .next()
        .ok_or_else(|| TufError("missing HTTP status code".into()))?;
    code.parse::<u16>()
        .map_err(|_| TufError(format!("invalid HTTP status code: {code}")))
}

fn read_chunked_body<R: BufRead>(reader: &mut R, max_bytes: u64) -> Result<Vec<u8>, TufError> {
    let mut body = Vec::new();
    loop {
        let mut size_line = String::new();
        let n = reader
            .read_line(&mut size_line)
            .map_err(|e| TufError(format!("read chunk size: {e}")))?;
        if n == 0 {
            return Err(TufError("unexpected EOF in chunked body".into()));
        }
        let size_hex = size_line.split(';').next().unwrap_or("").trim();
        let chunk_len = u64::from_str_radix(size_hex, 16)
            .map_err(|_| TufError(format!("invalid chunk size: {size_hex}")))?;
        if chunk_len == 0 {
            break;
        }
        if (body.len() as u64).saturating_add(chunk_len) > max_bytes {
            return Err(TufError("chunked HTTP response exceeds byte limit".into()));
        }
        let start = body.len();
        body.resize(start + chunk_len as usize, 0);
        reader
            .read_exact(&mut body[start..])
            .map_err(|e| TufError(format!("read chunk payload: {e}")))?;
        let mut crlf = [0u8; 2];
        reader
            .read_exact(&mut crlf)
            .map_err(|e| TufError(format!("read chunk terminator: {e}")))?;
    }
    Ok(body)
}

fn read_bounded_eof<R: Read>(reader: &mut R, max_bytes: u64) -> Result<Vec<u8>, TufError> {
    let mut body = Vec::new();
    let mut buf = [0u8; READ_CHUNK_BYTES];
    loop {
        let n = reader
            .read(&mut buf)
            .map_err(|e| TufError(format!("read HTTP body: {e}")))?;
        if n == 0 {
            break;
        }
        if (body.len() as u64).saturating_add(n as u64) > max_bytes {
            return Err(TufError("HTTP response body exceeds byte limit".into()));
        }
        body.extend_from_slice(&buf[..n]);
    }
    Ok(body)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{net::TcpListener, thread};

    fn spawn_single_response_server(response: &'static [u8]) -> (Url, thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        let addr = listener.local_addr().expect("local addr");
        let handle = thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut req_buf = [0u8; 1024];
                let _ = stream.read(&mut req_buf);
                let _ = stream.write_all(response);
            }
        });
        let url = Url::parse(&format!("http://{addr}/targets.json")).expect("url");
        (url, handle)
    }

    #[test]
    fn http_get_bounded_reads_content_length_response() {
        let (url, handle) = spawn_single_response_server(
            b"HTTP/1.1 200 OK\r\nContent-Length: 11\r\n\r\nhello world",
        );
        let body = http_get_bounded(&url, 64, Duration::from_secs(2), Duration::from_secs(2))
            .expect("get ok")
            .expect("200 body");
        handle.join().expect("server thread");
        assert_eq!(body, b"hello world");
    }

    #[test]
    fn http_get_bounded_reads_chunked_response() {
        let (url, handle) = spawn_single_response_server(
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhello\r\n6\r\n world\r\n0\r\n\r\n",
        );
        let body = http_get_bounded(&url, 64, Duration::from_secs(2), Duration::from_secs(2))
            .expect("get ok")
            .expect("200 body");
        handle.join().expect("server thread");
        assert_eq!(body, b"hello world");
    }

    #[test]
    fn http_get_bounded_rejects_oversize_content_length() {
        let (url, handle) =
            spawn_single_response_server(b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\nshort");
        let err = http_get_bounded(&url, 16, Duration::from_secs(2), Duration::from_secs(2))
            .expect_err("oversize rejected");
        handle.join().expect("server thread");
        assert!(err.to_string().contains("exceeds limit"));
    }

    #[test]
    fn validate_base_url_rejects_non_http_and_credentials() {
        let file_url = Url::parse("file:///tmp/repo").expect("url");
        assert!(validate_base_url(&file_url).is_err());
        let cred_url = Url::parse("http://user:pass@127.0.0.1:8080/meta").expect("url");
        assert!(validate_base_url(&cred_url).is_err());
        assert!(validate_relative_path("../escape.bin").is_err());
    }
}

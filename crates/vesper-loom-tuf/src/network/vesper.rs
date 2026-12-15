//! Bounded live HTTP/1.1 network TUF client.
//!
//! Vesper chooses filenames and byte budgets, builds GET requests, and
//! decodes response fragments. The host owns timed streams and a private
//! directory. Only [`crate::verify_target_attempt`] can authorize bytes.

use super::{
    MAX_HEADER_BYTES, NetworkRequest, READ_CHUNK_BYTES, StagedRepository, connect,
    validate_base_url, validate_relative_path, verify_staged,
};
use crate::{TufError, VerificationAttempt, binding};
use std::{
    fs,
    io::{Read, Write},
    path::Path,
    time::Duration,
};
use tempfile::TempDir;
use url::Url;
// http.ves decoder results. Any unrecognized value fails closed.
const MORE: u64 = 0;
const COMPLETE: u64 = 1;
const MISSING: u64 = 2;
const LIMIT: u64 = 4;
const BAD_STATUS: u64 = 5;
// fetch.ves staging actions.
const REQUEST_METADATA: u64 = 1;
const REQUEST_TARGET: u64 = 2;
const EXHAUSTED: u64 = 4;
const REQUIRED: u64 = 5;
const RESOLVE_TARGET: u64 = 6;

/// The verifier supplies the selected role's SHA-256 after authenticating
/// the staged metadata and applying the complete delegation search.
pub(crate) struct ConsistentTarget {
    base: Url,
    max_bytes: u64,
    connect_timeout: Duration,
    read_timeout: Duration,
}

impl ConsistentTarget {
    pub(crate) fn stage(&self, root: &Path, target: &str, digest: &[u8]) -> Result<(), TufError> {
        let path = binding::tuf_consistent_target(target, digest);
        let name = std::str::from_utf8(&path).map_err(|e| TufError(e.to_string()))?;
        let url = join_url(&self.base, name)?;
        let bytes = http_get_bounded(
            &url,
            self.max_bytes,
            self.connect_timeout,
            self.read_timeout,
        )?
        .ok_or_else(|| TufError(format!("target not found: {name}")))?;
        write_staged_file(root, name, &bytes)
    }
}

/// Stage a snapshot with the Vesper fetch plan and HTTP decoder. The
/// same offline verifier authorizes both the legacy and candidate paths.
pub async fn verify_network_target(request: NetworkRequest) -> VerificationAttempt {
    let staged = stage_network_repository(&request);
    verify_staged(request, staged).await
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

    let limits = &request.limits;
    crate::validate_limits(limits)?;
    let initial_root = match &request.previous {
        Some(checkpoint) => checkpoint
            .state
            .roots
            .last()
            .ok_or_else(|| TufError("invalid checkpoint root chain".into()))?,
        None => &request.bootstrap_root,
    };
    let mut plan = binding::tuf_fetch_start(
        initial_root.len() as u64,
        limits.metadata_file_bytes,
        limits.metadata_total_bytes,
        limits.target_bytes,
        limits.targets_total_bytes,
        limits.files as u64,
        limits.roles as u64,
        limits.root_updates as u64,
    )
    .get()
    .ok_or_else(|| TufError("initial root exceeds metadata limit".into()))?;
    let mut document = Some(initial_root.clone());
    let mut pending = Vec::new();
    let deferred = loop {
        if let Some(bytes) = &document {
            crate::validate_json_bounds(bytes, limits)?;
        }
        let mut path = Vec::new();
        let action = binding::tuf_fetch_next(
            &mut plan,
            &request.target_name,
            document.as_deref().unwrap_or_default(),
            document.is_none(),
            &mut pending,
            &mut path,
        );
        let (base, root) = match action {
            REQUEST_METADATA => (&request.metadata_base_url, &metadata_dir),
            REQUEST_TARGET => (&request.targets_base_url, &targets_dir),
            RESOLVE_TARGET => {
                break Some(ConsistentTarget {
                    base: request.targets_base_url.clone(),
                    max_bytes: plan.max_bytes,
                    connect_timeout: request.connect_timeout,
                    read_timeout: request.read_timeout,
                });
            }
            EXHAUSTED => return Err(TufError("TUF staging exceeds limits".into())),
            REQUIRED => return Err(TufError("missing required TUF metadata or target".into())),
            _ => return Err(TufError("invalid TUF metadata or target name".into())),
        };
        let name = std::str::from_utf8(&path).map_err(|e| TufError(e.to_string()))?;
        validate_relative_path(name)?;
        let url = join_url(base, name)?;
        document = http_get_bounded(
            &url,
            plan.max_bytes,
            request.connect_timeout,
            request.read_timeout,
        )?;
        if let Some(bytes) = &document {
            write_staged_file(root, name, bytes)?;
        }
        if action == REQUEST_TARGET {
            if document.is_none() {
                return Err(TufError(format!("target not found: {name}")));
            }
            break None;
        }
    };

    Ok(StagedRepository {
        _dir: dir,
        metadata_dir,
        targets_dir,
        deferred,
    })
}

fn write_staged_file(root: &Path, relative: &str, bytes: &[u8]) -> Result<(), TufError> {
    let dest = root.join(relative);
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).map_err(|e| TufError(format!("create parent dir: {e}")))?;
    }
    // Snapshot role names are untrusted. Refuse to replace even a file
    // already fetched by this operation (including on case-folding hosts).
    fs::File::create_new(&dest)
        .and_then(|mut file| file.write_all(bytes))
        .map_err(|e| TufError(format!("write staged file: {e}")))
}

// Treat each metadata-provided name as path segments on the configured
// origin. A colon, percent sign or query delimiter is part of the name.
fn join_url(base: &Url, relative: &str) -> Result<Url, TufError> {
    validate_relative_path(relative)?;
    let mut url = base.clone();
    url.path_segments_mut()
        .map_err(|_| TufError("invalid repository URL".into()))?
        .pop_if_empty()
        .extend(relative.split('/'));
    Ok(url)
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
    let request = binding::tuf_http_get(url.path(), host, u64::from(port));
    if request.is_empty() {
        return Err(TufError("invalid HTTP request target".into()));
    }
    stream
        .write_all(&request)
        .map_err(|e| TufError(format!("write HTTP request: {e}")))?;
    read_response(stream, max_bytes)
}

// Each ABI call borrows the fixed line buffer and emits only this read's
// body bytes. Never pass the growing target across the boundary again.
fn read_response(mut stream: impl Read, max_bytes: u64) -> Result<Option<Vec<u8>>, TufError> {
    let mut decoder = binding::repr::HttpDecoder {
        phase: 0,
        status: 0,
        lines: 0,
        header_bytes: 0,
        line_len: 0,
        received: 0,
        remaining: 0,
        has_length: Default::default(),
        chunked: Default::default(),
    };
    let mut scratch = [0; MAX_HEADER_BYTES];
    let mut buf = [0; READ_CHUNK_BYTES];
    let mut body = Vec::new();
    let mut fragment = Vec::new();
    loop {
        let count = stream
            .read(&mut buf)
            .map_err(|e| TufError(format!("read HTTP response: {e}")))?;
        fragment.clear();
        let result = binding::tuf_http_feed(
            &mut decoder,
            &mut scratch,
            &buf[..count],
            max_bytes,
            &mut fragment,
        );
        match result {
            MORE | COMPLETE => {
                body.extend_from_slice(&fragment);
                if result == COMPLETE {
                    return Ok(Some(body));
                }
            }
            MISSING => return Ok(None),
            LIMIT => return Err(TufError("HTTP response exceeds limit".into())),
            BAD_STATUS => {
                return Err(TufError(format!(
                    "unexpected HTTP status {}",
                    decoder.status
                )));
            }
            _ => return Err(TufError("malformed or truncated HTTP response".into())),
        }
    }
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
    fn http_decoder_handles_every_read_boundary() {
        struct Fragments<'a> {
            bytes: &'a [u8],
            width: usize,
        }
        impl Read for Fragments<'_> {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                let len = self.width.min(buf.len());
                self.bytes.read(&mut buf[..len])
            }
        }
        for bytes in [
            &b"HTTP/1.1 200 OK\r\ncontent-length: 5\r\n\r\nabcde"[..],
            b"HTTP/1.0 200 OK\r\n\r\nabcde",
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: CHUNKED\r\n\r\n3;test=first\r\nabc\r\n2\r\nde\r\n0\r\nX-Test: ok\r\n\r\n",
        ] {
            for width in 1..=bytes.len() {
                let read = || Fragments { bytes, width };
                assert_eq!(read_response(read(), 5).unwrap().unwrap(), b"abcde");
                assert!(read_response(read(), 4).is_err());
            }
        }
    }

    #[test]
    fn http_decoder_rejects_truncation_ambiguity_and_overflow() {
        for bytes in [
            &b"HTTP/1.1 200 OK\r\nContent-Length: 3\r\n\r\nab"[..],
            b"HTTP/1.1 200 OK\r\nContent-Length: 1\r\nContent-Length: 2\r\n\r\nab",
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nContent-Length: 0\r\n\r\n0\r\n\r\n",
            b"HTTP/1.1 200 OK\r\nContent-Length: 18446744073709551616\r\n\r\n",
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n10000000000000000\r\n\r\n",
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n1\r\naXX0\r\n\r\n",
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n1\r\na\r\n0\r\n",
            b"HTTP/1.1 302 Found\r\nLocation: /other\r\n\r\n",
        ] {
            assert!(read_response(bytes, u64::MAX).is_err(), "{bytes:?}");
        }
        let overlong = "X".repeat(MAX_HEADER_BYTES);
        assert!(read_response(overlong.as_bytes(), 1).is_err());
        assert!(binding::tuf_http_get("/ok\r\nX-Test: injected", "localhost", 80).is_empty());
    }

    #[test]
    fn metadata_names_are_literal_relative_paths() {
        let base = Url::parse("http://example.test/metadata/").unwrap();
        let joined = join_url(&base, "roles/a:b?x#y%2f.json").unwrap();
        assert_eq!(
            joined.as_str(),
            "http://example.test/metadata/roles/a:b%3Fx%23y%252f.json"
        );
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

use axum::{
    body::Body,
    http::{header, HeaderMap, Method, StatusCode},
    response::{IntoResponse, Response},
};
use std::{io::{ErrorKind, SeekFrom}, path::Path};
use tokio::{
    fs::File,
    io::{AsyncReadExt, AsyncSeekExt},
};
use tokio_util::io::ReaderStream;

const VIDEO_PATH: &str = "storage/sample.mp4";
// Read in bounded chunks instead of allocating a buffer the size of the video.
// Other HTTP and OS buffers also contribute to memory usage.
const CHUNK_SIZE: usize = 64 * 1024;

// An enum expresses the three possible decisions without magic numbers.
// Partial uses inclusive byte offsets, as required by HTTP Range.
#[derive(Debug, PartialEq, Eq)]
enum Selection {
    Full,
    Partial { start: u64, end: u64 },
    Unsatisfiable,
}

// Support one byte range: start-end, start-, or -suffix.
// Ignore malformed, unknown-unit and multi-range requests in v0.
fn select_range(value: &str, size: u64) -> Selection {
    // &str borrows text without copying it. split_once returns an Option.
    // let-else extracts Some(...) or exits early on None.
    let Some((unit, range)) = value.trim().split_once('=') else {
        return Selection::Full;
    };
    if !unit.eq_ignore_ascii_case("bytes") || range.contains(',') {
        return Selection::Full;
    }
    let Some((first, last)) = range.split_once('-') else {
        return Selection::Full;
    };

    fn number(s: &str) -> Option<u64> {
        if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        s.parse().ok()
    }

    // A suffix range, e.g. bytes=-10, selects the final ten bytes.
    if first.is_empty() {
        let Some(suffix) = number(last) else {
            return Selection::Full;
        };
        if suffix == 0 || size == 0 {
            return Selection::Unsatisfiable;
        }
        return Selection::Partial {
            start: size.saturating_sub(suffix),
            end: size - 1,
        };
    }

    let Some(start) = number(first) else {
        return Selection::Full;
    };
    let requested_end = if last.is_empty() {
        None
    } else {
        let Some(end) = number(last) else {
            return Selection::Full;
        };
        if end < start {
            return Selection::Full;
        }
        Some(end)
    };

    // Offsets are zero-based: the last byte is size - 1.
    // Reject out-of-bounds starts before subtracting from size.
    if start >= size {
        return Selection::Unsatisfiable;
    }
    Selection::Partial {
        start,
        end: requested_end.unwrap_or(size - 1).min(size - 1),
    }
}

pub async fn video(method: Method, headers: HeaderMap) -> Response {
    // The public endpoint always serves our one local sample.
    serve_video(Path::new(VIDEO_PATH), method, headers).await
}

// Accepting a path here allows tests to use a tiny temporary file instead
// of needing a real MP4. The path is not supplied by the HTTP client.
async fn serve_video(path: &Path, method: Method, headers: HeaderMap) -> Response {
    // Each request opens its own file handle and therefore has its own cursor.
    // mut is needed because seek() and reading change the cursor.
    let mut file = match File::open(path).await {
        Ok(file) => file,
        Err(error) if error.kind() == ErrorKind::NotFound => {
            return (StatusCode::NOT_FOUND, "Place sample.mp4 in backend/storage/").into_response();
        }
        Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    };
    // Get the file length from metadata, without reading its contents.
    let size = match file.metadata().await {
        Ok(metadata) if metadata.is_file() => metadata.len(),
        _ => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    };

    // HEAD returns full-resource headers. If-Range is not supported yet,
    // so conservatively return the entire representation when it is present.
    let selection = if method == Method::GET
        && !headers.contains_key(header::IF_RANGE)
        && headers.get_all(header::RANGE).iter().count() == 1
    {
        headers
            .get(header::RANGE)
            .and_then(|value| value.to_str().ok())
            .map_or(Selection::Full, |value| select_range(value, size))
    } else {
        Selection::Full
    };

    let mut response = axum::http::Response::builder()
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::CACHE_CONTROL, "no-store");

    // match handles each enum variant explicitly. The resulting tuple gives
    // us the starting offset and number of bytes to send.
    let (start, length) = match selection {
        Selection::Full => {
            response = response.status(StatusCode::OK);
            (0, size)
        }
        Selection::Partial { start, end } => {
            response = response
                .status(StatusCode::PARTIAL_CONTENT)
                .header(header::CONTENT_RANGE, format!("bytes {start}-{end}/{size}"));
            // Both endpoints are inclusive: bytes 10-19 contain 10 bytes.
            (start, end - start + 1)
        }
        Selection::Unsatisfiable => {
            return response
                .status(StatusCode::RANGE_NOT_SATISFIABLE)
                .header(header::CONTENT_RANGE, format!("bytes */{size}"))
                .header(header::CONTENT_LENGTH, "0")
                .body(Body::empty())
                .expect("valid response headers");
        }
    };

    response = response
        .header(header::CONTENT_TYPE, "video/mp4")
        .header(header::CONTENT_LENGTH, length.to_string());

    if method == Method::HEAD || length == 0 {
        return response.body(Body::empty()).expect("valid response headers");
    }

    // Seeking moves the cursor; it does not read all preceding bytes.
    if file.seek(SeekFrom::Start(start)).await.is_err() {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    }

    // Limit the reader to the selected range, and stream bounded chunks.
    // Never read the complete video into a Vec or allocate the range length.
    // take() moves ownership of the file into the limited reader. The stream
    // owns that reader, so the file stays open after this function returns.
    // Axum polls the stream as it sends the response. Dropping the stream
    // releases its file handle, including when a client disconnects.
    let stream = ReaderStream::with_capacity(file.take(length), CHUNK_SIZE);
    response
        .body(Body::from_stream(stream))
        .expect("valid response headers")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closed_range() {
        assert_eq!(select_range("bytes=10-19", 100), Selection::Partial { start: 10, end: 19 });
    }

    #[test]
    fn open_ended_range() {
        assert_eq!(select_range("bytes=90-", 100), Selection::Partial { start: 90, end: 99 });
    }

    #[test]
    fn suffix_range() {
        assert_eq!(select_range("bytes=-10", 100), Selection::Partial { start: 90, end: 99 });
        assert_eq!(select_range("bytes=-200", 100), Selection::Partial { start: 0, end: 99 });
    }

    #[test]
    fn clamp_end_to_file_size() {
        assert_eq!(select_range("bytes=95-200", 100), Selection::Partial { start: 95, end: 99 });
    }

    #[test]
    fn unsatisfiable_ranges() {
        assert_eq!(select_range("bytes=100-", 100), Selection::Unsatisfiable);
        assert_eq!(select_range("bytes=0-", 0), Selection::Unsatisfiable);
        assert_eq!(select_range("bytes=-0", 100), Selection::Unsatisfiable);
    }

    #[test]
    fn unsupported_or_malformed_ranges_are_ignored() {
        for value in ["items=0-1", "bytes=0-1,3-4", "bytes=20-10", "bytes=abc-", "bytes=+1-2", "bytes=-"] {
            assert_eq!(select_range(value, 100), Selection::Full);
        }
    }

    #[tokio::test]
    async fn response_contains_only_requested_bytes() {
        // A real MP4 is unnecessary here: the server only transports bytes.
        let path = std::env::temp_dir().join(format!(
            "loltube-range-test-{}-{}.bin",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("system clock")
                .as_nanos()
        ));

        // Remove the test file even if an assertion panics.
        struct TestFile(std::path::PathBuf);
        impl Drop for TestFile {
            fn drop(&mut self) {
                let _ = std::fs::remove_file(&self.0);
            }
        }
        let file = TestFile(path);
        tokio::fs::write(&file.0, b"0123456789").await.expect("write fixture");

        let mut headers = HeaderMap::new();
        headers.insert(header::RANGE, "bytes=2-5".parse().unwrap());

        let response = serve_video(&file.0, Method::GET, headers).await;
        assert_eq!(response.status(), StatusCode::PARTIAL_CONTENT);
        assert_eq!(response.headers()[header::CONTENT_RANGE], "bytes 2-5/10");
        assert_eq!(response.headers()[header::CONTENT_LENGTH], "4");

        // Collecting the body is fine in a test with a tiny known payload.
        // The real server never collects the whole video.
        let body = axum::body::to_bytes(response.into_body(), 10).await.unwrap();
        assert_eq!(body.as_ref(), b"2345");

        let response = serve_video(&file.0, Method::GET, HeaderMap::new()).await;
        assert_eq!(response.status(), StatusCode::OK);
        let body = axum::body::to_bytes(response.into_body(), 10).await.unwrap();
        assert_eq!(body.as_ref(), b"0123456789");

        let response = serve_video(&file.0, Method::HEAD, HeaderMap::new()).await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()[header::CONTENT_LENGTH], "10");
        assert!(axum::body::to_bytes(response.into_body(), 10).await.unwrap().is_empty());

        let mut headers = HeaderMap::new();
        headers.insert(header::RANGE, "bytes=10-".parse().unwrap());
        let response = serve_video(&file.0, Method::GET, headers).await;
        assert_eq!(response.status(), StatusCode::RANGE_NOT_SATISFIABLE);
        assert_eq!(response.headers()[header::CONTENT_RANGE], "bytes */10");
    }

}

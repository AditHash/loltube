use axum::{
    body::Body,
    http::{header, HeaderMap, Method, StatusCode},
    response::{IntoResponse, Response},
};
use std::io::{ErrorKind, SeekFrom};
use tokio::{
    fs::File,
    io::{AsyncReadExt, AsyncSeekExt},
};
use tokio_util::io::ReaderStream;

const VIDEO_PATH: &str = "storage/sample.mp4";
const CHUNK_SIZE: usize = 64 * 1024;

#[derive(Debug, PartialEq, Eq)]
enum Selection {
    Full,
    Partial { start: u64, end: u64 },
    Unsatisfiable,
}

// Support one byte range: start-end, start-, or -suffix.
// Ignore malformed, unknown-unit and multi-range requests in v0.
fn select_range(value: &str, size: u64) -> Selection {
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

    if start >= size {
        return Selection::Unsatisfiable;
    }
    Selection::Partial {
        start,
        end: requested_end.unwrap_or(size - 1).min(size - 1),
    }
}

pub async fn video(method: Method, headers: HeaderMap) -> Response {
    let mut file = match File::open(VIDEO_PATH).await {
        Ok(file) => file,
        Err(error) if error.kind() == ErrorKind::NotFound => {
            return (StatusCode::NOT_FOUND, "Place sample.mp4 in backend/storage/").into_response();
        }
        Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    };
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

    let (start, length) = match selection {
        Selection::Full => {
            response = response.status(StatusCode::OK);
            (0, size)
        }
        Selection::Partial { start, end } => {
            response = response
                .status(StatusCode::PARTIAL_CONTENT)
                .header(header::CONTENT_RANGE, format!("bytes {start}-{end}/{size}"));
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

    if file.seek(SeekFrom::Start(start)).await.is_err() {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    }

    // Limit the reader to the selected range, and stream bounded chunks.
    // Never read the complete video into a Vec or allocate the range length.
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
}

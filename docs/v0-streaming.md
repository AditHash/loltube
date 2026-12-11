# v0: Learn HTTP video streaming

Goal: serve a local MP4 and let the browser seek without loading the entire file
into server memory. Read main.rs first, then streaming.rs.

## 1. Start the server

In main.rs, #[tokio::main] sets up the asynchronous runtime. The Router maps
GET /health and GET /video to handlers. A TcpListener binds to loopback port
3000. axum::serve accepts connections and dispatches requests.

async fn returns a future. .await lets the runtime suspend the task while it
waits for I/O. Tokio's regular file APIs currently use blocking work internally
on a separate thread pool; async does not mean the disk itself is nonblocking.
The ? operator returns an error to the caller instead of panicking.

## 2. Understand the HTTP request

A 10-byte file contains 0123456789. If the client asks for Range: bytes=2-5,
it expects HTTP 206, Content-Range: bytes 2-5/10, Content-Length: 4, and body
2345. Byte offsets are zero-based and inclusive.

| Header | Selected bytes for a 10-byte file |
| --- | --- |
| No Range | 0-9, HTTP 200 |
| bytes=2-5 | 2-5, HTTP 206 |
| bytes=7- | 7-9, HTTP 206 |
| bytes=-3 | 7-9, HTTP 206 |
| bytes=7-50 | 7-9, HTTP 206 |
| bytes=10- | HTTP 416, no body |

A HEAD request returns the full representation's headers, without a body.
v0 ignores malformed, multiple, or unsupported ranges and returns HTTP 200.
Numbers beyond u64 are also treated as unsupported in this teaching version.
No validators or conditional cache handling yet.

## 3. Read select_range

This pure function needs only a header string and a file size.
It does not open a file or do any networking. That makes it easy to unit test.

- &str is a borrowed string slice.
- Option describes a value that might not exist.
- let Some(...) = ... else { ... } exits early when parsing fails.
- The Selection enum distinguishes full, partial and unsatisfiable requests.
- match forces the caller to handle each variant.
- u64 represents nonnegative offsets and supports large files.

## 4. Read serve_video

The handler opens a separate file handle for every request. It reads metadata
to get the size, selects the range, then constructs the response headers.

seek moves the cursor to the starting offset, without reading the preceding
bytes. take limits the amount of data that can be read. ReaderStream converts
the limited reader to a stream with a 64 KiB chunk capacity. Body::from_stream
makes that stream the HTTP response body.

Ownership is important: take consumes the file handle, and the resulting
reader is moved into the response stream. The handler can return while the
response is still transmitting. Rust drops the file handle when the stream is
dropped. Each request has its own cursor; concurrent viewers don't fight over
one shared file position.

The application does not allocate a buffer the size of the requested range.
This does not mean total memory usage is 64 KiB per viewer: network buffers,
runtime tasks, filesystem internals and other allocations also matter.
HTTP, TCP and disk chunk boundaries need not be the same.

## 5. Playback vs streaming

The backend transports bytes; it does not decode frames or choose timestamps.
The browser parses the MP4 container and its indexes, decodes the video/audio,
and chooses which byte offsets to request. The MP4 must have compatible codecs.
A file with metadata at the beginning (fast start) can improve initial playback.
Adaptive bitrate and HLS are separate future topics.

## 6. Experiments (do these yourself)

1. Run cargo test from backend/. Read each test, predict the result first.
2. Start cargo run with storage/sample.mp4 and open /video in a browser.
3. In DevTools > Network, inspect Range, Content-Range and status. Seek to a
   position outside the buffered region and look for new requests. Browser
   behavior depends on buffering and the MP4's layout.
4. Request bytes=0-1023 with curl. Predict and verify the length of the body.
5. Request a suffix, an open-ended range and a range outside the file.
6. Temporarily change end - start + 1 to end - start. Run cargo test, explain
   the failure, and restore the code.
7. Temporarily remove take(length). Explain why the response body could exceed
   Content-Length. Restore it before browser testing.
8. Change the chunk size to 4 KiB and 256 KiB. Use a large local file and compare
   elapsed time and process memory. Do not assume larger means faster.

Questions before moving to v1:
- Why use u64 instead of u32 for offsets?
- Why do we seek instead of reading from byte zero?
- What happens if a client disconnects during playback?
- What is the difference between a byte offset and a timestamp?
- Why is one file handle per request useful?
- Why is streaming a file different from transcoding it?

## Limitations

Local learning server only. One static MP4, single byte ranges, no authentication,
upload, multi-range responses, file mutation handling, caching or HLS. Keep the
sample unchanged while serving it. Do not expose this version to the internet.
The tests must be run locally before marking v0 complete.

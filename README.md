# LolTube

Questionable name. Serious engineering.

## v0 - local video streaming

A barebones Rust backend for learning HTTP video streaming. No database, upload API,
frontend, transcoding, cloud infrastructure, or authentication yet.

### Run locally

Install stable Rust via rustup, then from the repository root:

```powershell
cd backend
New-Item -ItemType Directory -Force storage
# Copy a browser-compatible MP4 to storage/sample.mp4
cargo run
```

Open http://127.0.0.1:3000/video in a browser. Use an MP4 with H.264 video and
AAC audio for broad compatibility. Keep the sample file unchanged while serving it.

### Endpoints

- GET /health - health check
- GET /video - full MP4 or a single requested byte range
- HEAD /video - metadata without a body

### Test

From backend/:

```powershell
cargo test
curl.exe -I http://127.0.0.1:3000/video
curl.exe -i http://127.0.0.1:3000/health
curl.exe -s -D - -H "Range: bytes=0-1023" -o first.bin http://127.0.0.1:3000/video
curl.exe -s -D - -H "Range: bytes=-1024" -o last.bin http://127.0.0.1:3000/video
curl.exe -s -D - -H "Range: bytes=999999999999-" -o NUL http://127.0.0.1:3000/video
```

For a sample larger than 1024 bytes, the first range returns HTTP 206 and exactly
1024 bytes. A range starting beyond the end returns HTTP 416. Without a range,
the backend streams HTTP 200 without reading the entire file into memory.

### How it works

1. Axum receives a request and opens the sample file.
2. Read its metadata and parse the optional Range header.
3. Tokio seeks to the requested offset.
4. A limited asynchronous reader emits chunks of up to 64 KiB.
5. Axum streams those chunks as the HTTP response body.

Single byte ranges only. Unsupported/malformed ranges fall back to HTTP 200;
valid but unsatisfiable ranges return 416. Conditional requests, multipart
ranges, video uploads, and public deployment are out of scope. The server binds
to loopback only. No sample video is committed.

Next: validate seeking in a browser, then add multiple local videos and uploads.

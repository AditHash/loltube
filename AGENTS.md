# LolTube development guidelines

This is a learning-first Rust video streaming project.

- Keep v0 limited to serving a local MP4 over HTTP with byte ranges.
- Prefer readable, idiomatic code with explicit control flow. Explain unfamiliar
  Rust constructs and non-obvious design choices in comments or docs.
- Do not add a dependency, abstraction, service or framework without a concrete
  need. Keep changes small and reviewable.
- Backend: Rust. Frontend later: React with TypeScript. Python is optional for
  future AI features only.
- Write focused tests for new behavior. Run cargo fmt, cargo check, and cargo test
  when Rust is available. Report any checks not run.
- Explain what was changed, why, and how the developer can verify it manually.
- Do not add AI attribution or co-author trailers to commits.
- Do not commit sample videos, secrets, generated binaries or build output.
- Do not move to the next feature until the current milestone is understood and
  verified. Avoid introducing uploads, databases, HLS, or other infrastructure
  into v0 without an explicit scope change.

mod streaming;

use axum::{routing::get, Router};

#[tokio::main]
async fn main() -> std::io::Result<()> {
    let app = Router::new()
        .route("/health", get(|| async { "OK" }))
        .route("/video", get(streaming::video));

    let listener = tokio::net::TcpListener::bind("127.0.0.1:3000").await?;
    println!("LolTube running at http://127.0.0.1:3000");
    axum::serve(listener, app).await
}

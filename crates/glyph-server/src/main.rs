use std::net::SocketAddr;
use std::path::PathBuf;
use anyhow::Result;
use glyph_server::{ServerDb, make_router};
use tracing::info;
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| EnvFilter::new("glyph_server=info,tower_http=info")),
        )
        .init();

    let port: u16 = std::env::var("PORT")
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(8080);

    let data_dir = std::env::var("DATA_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("./glyph-server-data"));

    info!(port, ?data_dir, "Starting Glyph Server");

    let db = ServerDb::open(&data_dir)?;
    let app = make_router(db);

    let addr = SocketAddr::from(([0, 0, 0, 0], port));
    let listener = tokio::net::TcpListener::bind(addr).await?;
    info!("Glyph Server listening on http://{}", addr);

    axum::serve(listener, app).await?;
    Ok(())
}

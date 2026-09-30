pub mod db;
pub mod routes;

pub use db::ServerDb;
pub use routes::make_router;

pub async fn run_server(listener: tokio::net::TcpListener, app: axum::Router) -> anyhow::Result<()> {
    axum::serve(listener, app).await?;
    Ok(())
}

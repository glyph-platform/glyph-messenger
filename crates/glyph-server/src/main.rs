use std::path::PathBuf;
use anyhow::Result;
use glyph_crypto::Identity;
use glyph_protocol::{InviteTicket, SYNC_ALPN};
use glyph_server::{ServerDb, ServerProtocol};
use iroh::Endpoint;
use iroh::endpoint::presets;
use iroh::protocol::Router;
use iroh_blobs::BlobsProtocol;
use iroh_blobs::store::fs::FsStore;
use tracing::info;
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| EnvFilter::new("glyph_server=info,iroh=warn")),
        )
        .init();

    let data_dir = std::env::var("DATA_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("./glyph-server-data"));

    std::fs::create_dir_all(&data_dir)?;

    let identity = Identity::load_or_create(&data_dir.join("identity.key"))?;
    let db = ServerDb::open(&data_dir)?;

    let blobs_dir = data_dir.join("blobs");
    let blobs = FsStore::load(&blobs_dir).await?;
    let blobs_proto = BlobsProtocol::new(&blobs, None);

    let endpoint = Endpoint::builder(presets::N0)
        .secret_key(identity.secret().clone())
        .alpns(vec![
            SYNC_ALPN.to_vec(),
            iroh_blobs::ALPN.to_vec(),
        ])
        .bind()
        .await?;

    let _ = endpoint.online().await;

    let server_proto = ServerProtocol::new(identity.clone(), db, Some(blobs.clone()));
    let router = Router::builder(endpoint.clone())
        .accept(SYNC_ALPN, server_proto)
        .accept(iroh_blobs::ALPN, blobs_proto)
        .spawn();

    let relay_url = endpoint.addr().relay_urls().next().map(|u| u.to_string());
    let addrs = endpoint.addr().ip_addrs().map(|a| a.to_string()).collect();
    let ticket = InviteTicket::unsigned(
        identity.endpoint_id(),
        relay_url,
        addrs,
        "Glyph Server".into(),
    );
    let signed_ticket = identity.sign_ticket(ticket)?;
    let ticket_str = signed_ticket.encode_string()?;

    info!("============================================================");
    info!("Glyph Server is online via iroh!");
    info!("Endpoint ID: {}", identity.endpoint_id());
    info!("Server Ticket:\n{}", ticket_str);
    info!("============================================================");

    let _ = std::fs::write(data_dir.join("server.ticket"), &ticket_str);

    tokio::signal::ctrl_c().await?;
    info!("Shutting down Glyph Server...");
    let _ = router.shutdown().await;

    Ok(())
}

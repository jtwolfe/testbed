use anyhow::{Context, Result};
use iroh::endpoint::presets;
use iroh::{Endpoint, SecretKey};

/// Bind a localhost-friendly endpoint: no n0 relay required.
/// Peers find each other via the serialized `EndpointAddr` ticket.
pub async fn bind_endpoint(secret: SecretKey) -> Result<Endpoint> {
    // `Minimal` sets the rustls crypto provider. Empty does not, and bind fails.
    Endpoint::builder(presets::Minimal)
        .clear_ip_transports()
        .bind_addr("127.0.0.1:0")?
        .secret_key(secret)
        .bind()
        .await
        .context("bind iroh endpoint")
}

pub fn ticket_json(endpoint: &Endpoint) -> Result<String> {
    // Discovery may not have published any addresses yet at startup.
    let socket = endpoint
        .bound_sockets()
        .into_iter()
        .find(|s| s.ip().is_loopback())
        .context("no loopback socket")?;
    let addr = iroh::EndpointAddr::new(endpoint.id()).with_ip_addr(socket);
    serde_json::to_string(&addr).context("serialize endpoint addr")
}

pub fn parse_ticket(ticket: &str) -> Result<iroh::EndpointAddr> {
    let addr: iroh::EndpointAddr = serde_json::from_str(ticket).context("parse node ticket")?;
    anyhow::ensure!(
        addr.addrs.len() == 1 && addr.ip_addrs().any(|s| s.ip().is_loopback()),
        "expected a local node ticket"
    );
    Ok(addr)
}

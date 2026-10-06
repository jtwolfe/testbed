use anyhow::{Context, Result};
use iroh::endpoint::presets;
use iroh::{Endpoint, SecretKey};

/// Bind a localhost-friendly endpoint: no n0 relay required.
/// Peers find each other via the serialized `EndpointAddr` ticket.
pub async fn bind_endpoint(secret: SecretKey) -> Result<Endpoint> {
    // `Minimal` sets the rustls crypto provider. Empty does not, and bind fails.
    Endpoint::builder(presets::Minimal)
        .secret_key(secret)
        .bind()
        .await
        .context("bind iroh endpoint")
}

pub fn ticket_json(endpoint: &Endpoint) -> Result<String> {
    let addr = endpoint.addr();
    serde_json::to_string(&addr).context("serialize endpoint addr")
}

pub fn parse_ticket(ticket: &str) -> Result<iroh::EndpointAddr> {
    serde_json::from_str(ticket).context("parse node ticket")
}

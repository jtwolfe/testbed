use anyhow::{bail, Context, Result};
use iroh::endpoint::VarInt;
use iroh::{Endpoint, EndpointAddr, EndpointId};
use tracing::debug;

use tb_proto::frame::{read_json, write_json};
use tb_proto::{alpn, NodeRequest, NodeResponse};

#[derive(Clone)]
pub struct NodeClient {
    pub endpoint: Endpoint,
    pub addr: EndpointAddr,
    pub pin: EndpointId,
}

impl NodeClient {
    pub async fn rpc(&self, req: &NodeRequest) -> Result<NodeResponse> {
        let conn = self
            .endpoint
            .connect(self.addr.clone(), alpn::ALPN)
            .await
            .context("iroh connect to node")?;
        if conn.remote_id() != self.pin {
            conn.close(VarInt::from_u32(0), b"pin_mismatch");
            bail!("pin mismatch: {} != {}", conn.remote_id(), self.pin);
        }
        let (mut send, mut recv) = conn.open_bi().await.context("open bi")?;
        write_json(&mut send, req).await?;
        send.finish()?;
        let resp: NodeResponse = read_json(&mut recv).await?;
        debug!(op = req.request_id(), "rpc ok");
        Ok(resp)
    }
}

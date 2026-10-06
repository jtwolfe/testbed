use std::sync::Arc;

use iroh::endpoint::{Connection, VarInt};
use iroh::protocol::{AcceptError, ProtocolHandler};
use iroh::EndpointId;
use tracing::{info, warn};

use crate::state::NodeState;
use tb_proto::frame::{read_json, write_json};
use tb_proto::{ErrorBody, ErrorCode, NodeRequest, NodeResponse};

#[derive(Clone)]
pub struct NodeProtocol {
    pub state: Arc<NodeState>,
    pub pin: EndpointId,
}

impl std::fmt::Debug for NodeProtocol {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NodeProtocol")
            .field("pin", &self.pin)
            .finish()
    }
}

impl ProtocolHandler for NodeProtocol {
    async fn accept(&self, connection: Connection) -> Result<(), AcceptError> {
        let remote = connection.remote_id();
        if remote != self.pin {
            warn!(%remote, pin = %self.pin, "tb-node/1 deny: pin mismatch");
            connection.close(VarInt::from_u32(0), b"pin_mismatch");
            return Ok(());
        }
        info!(%remote, "tb-node/1 accept");
        while let Ok((mut send, mut recv)) = connection.accept_bi().await {
            let req: NodeRequest = match read_json(&mut recv).await {
                Ok(r) => r,
                Err(e) => {
                    warn!(%e, "frame read");
                    let err = NodeResponse::err(ErrorBody::new(
                        ErrorCode::INVALID,
                        e.to_string(),
                        "unknown",
                    ));
                    let _ = write_json(&mut send, &err).await;
                    let _ = send.finish();
                    continue;
                }
            };
            let resp = self.state.handle(req).await;
            if write_json(&mut send, &resp).await.is_err() {
                break;
            }
            let _ = send.finish();
        }
        Ok(())
    }
}

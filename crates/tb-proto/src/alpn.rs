//! Gateway↔node ALPN. Locked by the M1–M4 design: `tb-node/1`.

pub const ALPN: &[u8] = b"tb-node/1";

pub fn alpn_str() -> &'static str {
    "tb-node/1"
}

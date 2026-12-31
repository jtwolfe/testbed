//! Length-prefixed frames, same layout as harmonics `dialtone-core`:
//! `frame := u32be length || bytes[length]`. Cap 1 MiB.

use anyhow::{bail, Context, Result};
use iroh::endpoint::{RecvStream, SendStream};
use serde::{de::DeserializeOwned, Serialize};

pub const MAX_FRAME: usize = 1024 * 1024;

pub async fn write_frame(send: &mut SendStream, payload: &[u8]) -> Result<()> {
    if payload.len() > MAX_FRAME {
        bail!("frame exceeds 1 MiB cap");
    }
    let len = (payload.len() as u32).to_be_bytes();
    send.write_all(&len).await.context("write len")?;
    send.write_all(payload).await.context("write payload")?;
    Ok(())
}

pub async fn read_frame(recv: &mut RecvStream) -> Result<Vec<u8>> {
    let mut lenb = [0u8; 4];
    recv.read_exact(&mut lenb).await.context("read len")?;
    let len = u32::from_be_bytes(lenb) as usize;
    if len > MAX_FRAME {
        bail!("peer sent frame of {len} bytes, cap is {MAX_FRAME}");
    }
    let mut buf = vec![0u8; len];
    if len > 0 {
        recv.read_exact(&mut buf).await.context("read payload")?;
    }
    Ok(buf)
}

pub async fn write_json<T: Serialize>(send: &mut SendStream, value: &T) -> Result<()> {
    let payload = serde_json::to_vec(value).context("serialize frame")?;
    write_frame(send, &payload).await
}

pub async fn read_json<T: DeserializeOwned>(recv: &mut RecvStream) -> Result<T> {
    let buf = read_frame(recv).await?;
    serde_json::from_slice(&buf).context("deserialize frame")
}

#[cfg(test)]
mod tests {
    #[test]
    fn max_frame_is_one_mib() {
        assert_eq!(super::MAX_FRAME, 1024 * 1024);
    }
}

//! Shared protocol for the desktop testbed.
//!
//! Framing copies the harmonics `dialtone-core` pattern (length-prefixed
//! frames, persisted iroh `SecretKey`) without depending on that private crate.

pub mod alpn;
pub mod error;
pub mod frame;
pub mod identity;
pub mod policy;
pub mod types;

pub use alpn::ALPN;
pub use error::{ErrorBody, ErrorCode};
pub use frame::{read_frame, write_frame, MAX_FRAME};
pub use identity::Identity;
pub use policy::{
    await_approval_decision, evaluate_requested_scopes, image_allowed, ApprovalState,
    IsolationConfig, IsolationLimits, NetworkMode, PolicyVerdict, SCOPE_RUN,
};
pub use types::*;

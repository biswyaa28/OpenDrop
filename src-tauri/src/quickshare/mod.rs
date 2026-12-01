//! Desktop-only Quick Share receiver primitives.
//!
//! Android's Quick Share speaks Nearby Connections over a TCP socket that an
//! mDNS advertisement points at. This module owns every layer of that stack:
//! the protobuf schemas, the UKEY2/SecureMessage cryptography, the mDNS beacon
//! and TCP accept loop, and the receive state machine that turns a connection
//! into an OpenDrop offer.

pub mod ble;
pub mod mdns;
pub mod proto;
pub mod receiver;
pub mod sender;
pub mod ukey2;

pub use mdns::QuickShareManager;

#[cfg(test)]
mod tests;

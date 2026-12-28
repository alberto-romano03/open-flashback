//! The camera's language: Bluetooth payloads and HTTP replies.
//!
//! Everything here is pure and documented byte by byte in `docs/PROTOCOL.md`.
//! All input comes from outside and may be malformed.

pub mod advert;
pub mod gatt;
pub mod http;
pub mod media;

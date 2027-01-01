//! Every rule and workflow of the app: protocol decoding, transfers, the roll
//! library and film looks. It reaches the outside world only through
//! `flashback-ports`, so it builds unchanged for every platform.

/// The frontend gets the types it needs from here.
pub use flashback_ports as ports;

pub mod app;
pub mod develop;
pub mod discovery;
pub mod edit;
pub mod film;
pub mod library;
pub mod messages;
pub mod pictures;
pub mod protocol;
pub mod self_timer;
pub mod studio;
pub mod token;
pub mod transfer;

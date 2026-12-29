//! Android implementations of the ports. Empty on other systems, so the
//! workspace still builds there.
#![cfg(target_os = "android")]

pub mod clock;
pub mod missing;

//! Traits and plain shared types that connect the rules in `flashback-core`
//! to the outside world. This crate performs no I/O and uses no OS APIs.
//!
//! A port is added together with its first implementation, so none of them is
//! designed on guesswork.

pub mod camera;
pub mod clock;
pub mod datetime;
pub mod edits;
pub mod filters;
pub mod fonts;
pub mod image;
pub mod library;
pub mod networks;
pub mod notifier;
pub mod owner;
pub mod settings;
pub mod sharing;
pub mod thumbnails;
pub mod trash;
pub mod written;

//! Tests with the complete app in a window that is never shown. They are the
//! slow ones, so GitHub leaves them out of its quick checks by their name:
//! `cargo test --workspace -- --skip screen::`

#[path = "../headless/mod.rs"]
mod headless;
#[path = "../setup/mod.rs"]
mod setup;

mod screen;

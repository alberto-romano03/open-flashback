//! iPhone implementations of the ports. On other systems only the parts that
//! do not need iOS are there, for their tests.
#![cfg_attr(
    target_os = "ios",
    allow(unsafe_code, reason = "iOS is called through Objective-C")
)]

#[cfg(target_os = "ios")]
pub mod bluetooth;
#[cfg(target_os = "ios")]
pub mod clock;
#[cfg(target_os = "ios")]
pub mod folders;
#[cfg(target_os = "ios")]
pub mod gallery;
#[cfg(target_os = "ios")]
pub mod keychain;
#[cfg(target_os = "ios")]
mod main_thread;
#[cfg(target_os = "ios")]
pub mod notifier;
pub mod patient_web;
#[cfg_attr(not(target_os = "ios"), allow(dead_code))]
mod rules;
#[cfg(target_os = "ios")]
pub mod share_sheet;
#[cfg(target_os = "ios")]
pub mod system;
#[cfg(target_os = "ios")]
pub mod wifi;

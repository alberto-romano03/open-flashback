//! Android implementations of the ports. On other systems only the parts that
//! do not need Android are there, for their tests.

#[cfg(target_os = "android")]
pub mod activity;
#[cfg(target_os = "android")]
pub mod bluetooth;
#[cfg(target_os = "android")]
pub mod clock;
#[cfg(target_os = "android")]
mod events;
#[cfg(target_os = "android")]
pub mod folders;
#[cfg(target_os = "android")]
pub mod gallery;
#[cfg(target_os = "android")]
pub mod keystore;
#[cfg(target_os = "android")]
pub mod notifier;
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
mod rules;
pub mod secrets;
#[cfg(target_os = "android")]
pub mod share_sheet;
#[cfg(target_os = "android")]
pub mod storage;
#[cfg(target_os = "android")]
pub mod wifi;

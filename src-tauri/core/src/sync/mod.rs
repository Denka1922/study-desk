//! Sync between the PC and the phone (see SYNC.md at the top of the repository).
//! Ports of desktop/sync/*.js. `crate::sync_crypto` holds the keys and sealed messages.

pub mod api;
pub mod lan;
pub mod page;
pub mod private_addr;
pub mod relay;
pub mod service;

//! The code both binaries share: the Jellyfin client, accounts, config, the poster cache,
//! the libmpv binding and the key table. Nothing here opens a window.

pub mod accounts;
pub mod address;
pub mod bindings;
pub mod config;
pub mod discovery;
pub mod homecache;
pub mod imagecache;
pub mod jellyfin;
pub mod mpv;
pub mod perf;
#[cfg(test)]
mod test_support;

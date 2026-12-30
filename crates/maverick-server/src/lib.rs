//! Maverick server.

#![forbid(unsafe_code)]

mod auth_gate;
pub mod fallback;
pub mod h2_acceptor;
pub mod relay;
pub mod server;
pub mod users;

#[cfg(all(feature = "experimental-h3", any(target_os = "linux", test)))]
mod response_timer;
mod runtime_metrics;

#[cfg(feature = "experimental-h3")]
pub use server::h3;
pub use server::{check_tls_material, run_server, start_server, ServerHandle};

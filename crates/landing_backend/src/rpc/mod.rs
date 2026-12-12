//! The backend's server functions. `#[api]` publishes each one, so the RPC
//! spec and the clients `leptoskit rpc generate` writes describe it.

// `#[server]` generates the `CheckHealth` struct the call crosses the wire
// as; it carries no doc comment of its own.
#![allow(missing_docs)]

use landing_shared::Health;
use leptoskit::rpc::api;
use leptoskit::rpc::server_fn::ServerFnError;
use leptoskit::rpc::server_fn::codec::GetUrl;
use leptoskit::rpc::server_fn::server;

/// Reports whether the backend is ready to receive requests.
#[api(crate = "leptoskit::rpc", tag = "health")]
// `name` keeps the struct `#[server]` generates apart from the `Health` it
// returns.
#[server(name = CheckHealth, endpoint = "health", input = GetUrl)]
// The server-function macro requires an async signature.
#[allow(clippy::unused_async)]
pub async fn health() -> Result<Health, ServerFnError> {
	Ok(Health { ready: true })
}

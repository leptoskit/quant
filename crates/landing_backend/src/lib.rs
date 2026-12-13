//! Backend implementation, kept out of browser and native application bundles.
//!
//! [`router`] mounts the backend's own HTTP endpoints, including
//! `GET /api/health` backed by [`rpc::health`]; the landing server merges it
//! in front of its pages.

use leptoskit::server::axum;
use leptoskit::server::axum::Json;
use leptoskit::server::axum::http::StatusCode;
use leptoskit::server::axum::response::IntoResponse;
use leptoskit::server::axum::routing::get;

pub mod rpc;

/// The backend's own axum routes, for endpoints that aren't server
/// functions.
pub fn router<S>() -> axum::Router<S>
where
	S: Clone + Send + Sync + 'static,
{
	axum::Router::new().route("/api/health", get(health_handler))
}

async fn health_handler() -> impl IntoResponse {
	match rpc::health().await {
		Ok(health) => Json(health).into_response(),
		Err(error) => (StatusCode::INTERNAL_SERVER_ERROR, error.ser().body).into_response(),
	}
}

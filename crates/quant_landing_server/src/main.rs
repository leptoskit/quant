//! Web SSR entrypoint. Application UI and backend handlers live in their
//! crates.
//!
//! All three landing pages (`/`, `/privacy`, and the static 404 page) have
//! deterministic initial HTML, so the server renders and pre-compresses them
//! once at startup. The home and privacy pages revalidate on navigation and
//! the unversioned hydration bundle is fetched from the current deployment.

use std::io::Write;
use std::path::Path;
use std::sync::Arc;

use flate2::Compression;
use flate2::write::GzEncoder;
use landing_app::App;
use landing_app::InitialPath;
use landing_app::shell;
use leptoskit::leptos::prelude::provide_context;
use leptoskit::server::GracefulShutdown;
use leptoskit::server::Readiness;
use leptoskit::server::axum::Router;
use leptoskit::server::axum::body::Body;
use leptoskit::server::axum::body::Bytes;
use leptoskit::server::axum::body::to_bytes;
use leptoskit::server::axum::extract::State;
use leptoskit::server::axum::http::HeaderMap;
use leptoskit::server::axum::http::HeaderName;
use leptoskit::server::axum::http::HeaderValue;
use leptoskit::server::axum::http::Method;
use leptoskit::server::axum::http::Request;
use leptoskit::server::axum::http::StatusCode;
use leptoskit::server::axum::http::header;
use leptoskit::server::axum::middleware::Next;
use leptoskit::server::axum::middleware::from_fn;
use leptoskit::server::axum::response::IntoResponse;
use leptoskit::server::axum::response::Response;
use leptoskit::server::axum::routing::get;
use leptoskit::server::leptos_axum::LeptosRoutes;
use leptoskit::server::leptos_axum::generate_route_list;
use leptoskit::server::leptos_axum::render_app_to_stream_with_context;
use leptoskit::server::tokio;
use leptoskit::server::tower::ServiceExt;
use leptoskit::server::tower_http::set_header::SetResponseHeaderLayer;

/// Maximum bytes accepted while collecting a pre-rendered SSR page at startup.
const MAX_PRERENDER_BYTES: usize = 8 * 1024 * 1024;

/// Revalidate documents before loading the current bundle at its fixed URLs.
const HTML_CACHE_CONTROL: HeaderValue = HeaderValue::from_static("public, no-cache");

/// Cache policy for 404 responses so newly deployed routes appear promptly.
const NOT_FOUND_CACHE_CONTROL: HeaderValue = HeaderValue::from_static("public, max-age=15");

/// Cache policy for `/assets` (fonts, favicon, static media).
const ASSETS_CACHE_CONTROL: HeaderValue =
	HeaderValue::from_static("public, max-age=86400, stale-while-revalidate=604800");

const HTML_CONTENT_TYPE: HeaderValue = HeaderValue::from_static("text/html; charset=utf-8");
const VARY_ACCEPT_ENCODING: HeaderValue = HeaderValue::from_static("accept-encoding");
const ENCODING_GZIP: HeaderValue = HeaderValue::from_static("gzip");

#[derive(Clone)]
struct CachedPage {
	status: StatusCode,
	cache_control: HeaderValue,
	raw: Bytes,
	gzip: Bytes,
	raw_len: HeaderValue,
	gzip_len: HeaderValue,
	raw_etag: HeaderValue,
	gzip_etag: HeaderValue,
}

impl CachedPage {
	fn from_html(status: StatusCode, cache_control: HeaderValue, raw: Bytes) -> Self {
		let mut encoder = GzEncoder::new(Vec::with_capacity(raw.len() / 4), Compression::best());
		encoder
			.write_all(&raw)
			.expect("in-memory gzip write cannot fail");
		let gzip = Bytes::from(encoder.finish().expect("in-memory gzip finish cannot fail"));
		let raw_len = HeaderValue::from(raw.len());
		let gzip_len = HeaderValue::from(gzip.len());
		let raw_etag = content_etag(&raw);
		let gzip_etag = content_etag(&gzip);

		Self {
			status,
			cache_control,
			raw,
			gzip,
			raw_len,
			gzip_len,
			raw_etag,
			gzip_etag,
		}
	}

	fn respond(&self, headers: &HeaderMap) -> Response {
		let use_gzip = accepts_gzip(headers) && self.gzip.len() < self.raw.len();
		let (body, content_length, etag) = if use_gzip {
			(&self.gzip, &self.gzip_len, &self.gzip_etag)
		} else {
			(&self.raw, &self.raw_len, &self.raw_etag)
		};
		let revalidatable = self.status == StatusCode::OK;

		if revalidatable && etag_matches(headers, etag) {
			return Response::builder()
				.status(StatusCode::NOT_MODIFIED)
				.header(header::ETAG, etag)
				.header(header::CACHE_CONTROL, &self.cache_control)
				.header(header::VARY, VARY_ACCEPT_ENCODING)
				.body(Body::empty())
				.expect("valid 304 response");
		}

		let mut builder = Response::builder()
			.status(self.status)
			.header(header::CONTENT_TYPE, HTML_CONTENT_TYPE)
			.header(header::CONTENT_LENGTH, content_length)
			.header(header::CACHE_CONTROL, &self.cache_control)
			.header(header::VARY, VARY_ACCEPT_ENCODING);

		if revalidatable {
			builder = builder.header(header::ETAG, etag);
		}

		if use_gzip {
			builder = builder.header(header::CONTENT_ENCODING, ENCODING_GZIP);
		}

		builder
			.body(Body::from(body.clone()))
			.expect("valid cached HTML response")
	}
}

struct PageCache {
	home: CachedPage,
	privacy: CachedPage,
	not_found: CachedPage,
}

fn content_etag(bytes: &[u8]) -> HeaderValue {
	HeaderValue::from_str(&format!("\"{}\"", blake3::hash(bytes))).expect("hex ETag is valid ASCII")
}

fn etag_matches(headers: &HeaderMap, etag: &HeaderValue) -> bool {
	let Ok(expected) = etag.to_str() else {
		return false;
	};
	let Some(raw) = headers.get(header::IF_NONE_MATCH) else {
		return false;
	};
	let Ok(value) = raw.to_str() else {
		return false;
	};
	value.split(',').any(|candidate| {
		let trimmed = candidate.trim();
		trimmed == "*" || trimmed == expected || trimmed.strip_prefix("W/") == Some(expected)
	})
}

fn accepts_gzip(headers: &HeaderMap) -> bool {
	headers.get_all(header::ACCEPT_ENCODING).iter().any(|val| {
		val.to_str().is_ok_and(|raw| {
			raw.split(',').any(|item| {
				let mut parts = item.split(';');
				let Some(enc) = parts.next() else {
					return false;
				};
				if !enc.trim().eq_ignore_ascii_case("gzip") {
					return false;
				}
				!parts.any(|param| {
					param
						.trim()
						.strip_prefix("q=")
						.or_else(|| param.trim().strip_prefix("Q="))
						.is_some_and(|q| q.trim().parse::<f32>().ok() == Some(0.0))
				})
			})
		})
	})
}

async fn prerender_page(
	ssr: &Router,
	path: &str,
	status: StatusCode,
	cache_control: HeaderValue,
) -> Result<CachedPage, Box<dyn std::error::Error>> {
	let request = Request::builder().uri(path).body(Body::empty())?;
	let response = ssr.clone().oneshot(request).await?;
	let html = to_bytes(response.into_body(), MAX_PRERENDER_BYTES).await?;
	Ok(CachedPage::from_html(status, cache_control, html))
}

async fn serve_home(State(cache): State<Arc<PageCache>>, headers: HeaderMap) -> Response {
	cache.home.respond(&headers)
}

async fn serve_privacy(State(cache): State<Arc<PageCache>>, headers: HeaderMap) -> Response {
	cache.privacy.respond(&headers)
}

async fn serve_not_found(State(cache): State<Arc<PageCache>>, headers: HeaderMap) -> Response {
	cache.not_found.respond(&headers)
}

fn package_router(directory: &Path) -> Router {
	leptoskit::server::static_files(directory).layer(from_fn(serve_uncached_package))
}

async fn serve_uncached_package(mut request: Request<Body>, next: Next) -> Response {
	let is_head = request.method() == Method::HEAD;
	let conditional_status = match *request.method() {
		Method::GET | Method::HEAD => package_precondition_status(request.headers()),
		_ => None,
	};

	// A rollout can replace a bundle with the same mtime, so this route has no
	// validators.
	let headers = request.headers_mut();
	for name in [
		header::IF_MODIFIED_SINCE,
		header::IF_UNMODIFIED_SINCE,
		header::IF_NONE_MATCH,
		header::IF_MATCH,
	] {
		headers.remove(name);
	}

	let has_if_range = headers.remove(header::IF_RANGE).is_some();
	// Preconditions come before ranges. If-Range has no validator to match, and
	// Range applies to GET.
	if conditional_status.is_some() || has_if_range || is_head {
		headers.remove(header::RANGE);
	}

	let mut response = next.run(request).await;

	// Let the file service resolve the representation first so missing files
	// still return 404.
	if let Some(status) = conditional_status.filter(|_| response.status().is_success()) {
		response = (status, [(header::VARY, VARY_ACCEPT_ENCODING)]).into_response();
	}

	// The static service's missing-file fallback also supplies a body for HEAD.
	if is_head {
		*response.body_mut() = Body::empty();
	}

	let headers = response.headers_mut();
	headers.remove(header::LAST_MODIFIED);
	headers.remove(header::ETAG);
	headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
	response
}

/// Resolve RFC 9110 tag preconditions for a representation without an entity
/// tag.
fn package_precondition_status(headers: &HeaderMap) -> Option<StatusCode> {
	let is_wildcard = |name: HeaderName| {
		let mut values = headers.get_all(name).iter();
		matches!((values.next(), values.next()), (Some(value), None) if value.as_bytes().trim_ascii() == b"*")
	};

	if headers.contains_key(header::IF_MATCH) && !is_wildcard(header::IF_MATCH) {
		return Some(StatusCode::PRECONDITION_FAILED);
	}

	is_wildcard(header::IF_NONE_MATCH).then_some(StatusCode::NOT_MODIFIED)
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
	// `leptoskit rpc spec` and `leptoskit rpc generate` run this binary with
	// `LEPTOSKIT_RPC_SPEC_OUT` set to read the published API: this writes it
	// there and exits, before anything below reads configuration or binds a
	// port. Otherwise it checks that no two functions share a route.
	leptoskit::rpc::spec::export_if_requested();

	let mut options = leptoskit::leptos::config::get_configuration(None)?.leptos_options;
	options.output_name = "landing_app".into();

	if std::env::var_os("LEPTOS_SITE_ROOT").is_none() {
		options.site_root = "dist/landing".into();
	}

	let address = options.site_addr;
	let package_dir = format!("{}/{}", options.site_root, options.site_pkg_dir);
	let assets_dir = format!("{}/assets", options.site_root);
	// `/readyz` answers 200 once every check passes, so a load balancer only
	// sends traffic to an instance that can serve it. Add a check with
	// `readiness.check("name")` for work that has to finish first.
	let readiness = Readiness::new();

	// Pre-render the three static pages once through the real Leptos SSR router
	// so the cached markup and hydration scripts stay byte-for-byte identical
	// to live SSR while serving straight from memory.
	let routes = generate_route_list(App);
	let app_options = options.clone();
	let page_options = options.clone();
	let ssr = Router::new()
		.leptos_routes(&options, routes, move || shell(app_options.clone()))
		.fallback(move |request: Request<Body>| {
			let options = page_options.clone();
			async move {
				let path = request.uri().path().to_owned();
				render_app_to_stream_with_context(
					move || provide_context(InitialPath(path.clone())),
					move || shell(options.clone()),
				)(request)
				.await
			}
		})
		.with_state(options.clone());

	let cache = Arc::new(PageCache {
		home: prerender_page(&ssr, "/", StatusCode::OK, HTML_CACHE_CONTROL).await?,
		privacy: prerender_page(&ssr, "/privacy", StatusCode::OK, HTML_CACHE_CONTROL).await?,
		not_found: prerender_page(
			&ssr,
			"/__not_found",
			StatusCode::NOT_FOUND,
			NOT_FOUND_CACHE_CONTROL,
		)
		.await?,
	});

	let assets_service = leptoskit::server::static_files(assets_dir.as_ref()).layer(
		SetResponseHeaderLayer::if_not_present(header::CACHE_CONTROL, ASSETS_CACHE_CONTROL),
	);
	let pages = Router::new()
		.route("/", get(serve_home))
		.route("/privacy", get(serve_privacy))
		.fallback(serve_not_found)
		.with_state(cache);

	// `leptos_routes` is also what registers every server function the app
	// publishes, such as the deploy checks' `GET /api/health`. The cached pages
	// replace its page routes, but the published API still belongs on the live
	// router, so register the server functions with an empty page listing.
	let api_options = options.clone();
	let api = Router::new()
		.leptos_routes(&options, Vec::new(), move || shell(api_options.clone()))
		.with_state(options);

	// The built files are served with their precompressed brotli and gzip
	// copies when the browser accepts them.
	let app = landing_backend::router()
		.nest_service("/pkg", package_router(Path::new(&package_dir)))
		.nest_service("/assets", assets_service)
		.merge(readiness.routes())
		.merge(api)
		.merge(pages);
	let listener = tokio::net::TcpListener::bind(address).await?;

	println!("listening on http://{address}");
	// Serves until Ctrl-C or the SIGTERM a container runtime sends. Then
	// `/readyz` fails, and after a few seconds for the load balancer to
	// notice, the server stops accepting and finishes the requests in flight.
	let shutdown = GracefulShutdown::new().readiness(&readiness);
	leptoskit::server::serve_listener_with(listener, app, shutdown).await?;

	Ok(())
}

#[cfg(test)]
mod tests;

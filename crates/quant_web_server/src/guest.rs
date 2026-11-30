//! Serve the product build's entry point and its exact local resources.

use std::io;
use std::net::SocketAddr;
use std::path::Path;

use axum::Router;
use axum::body::Bytes;
use axum::extract::Request;
use axum::http::HeaderName;
use axum::http::HeaderValue;
use axum::http::StatusCode;
use axum::http::header;
use axum::middleware;
use axum::middleware::Next;
use axum::response::IntoResponse;
use axum::response::Response;
use axum::routing::get;

mod assets;

use assets::Build;

const FILES: &[(&str, &str, &str)] = &[
	("/", "index.html", "text/html; charset=utf-8"),
	("/owner.css", "owner.css", "text/css; charset=utf-8"),
	("/owner.js", "owner.js", "text/javascript; charset=utf-8"),
	("/assets/splash.svg", "assets/splash.svg", "image/svg+xml"),
	(
		"/pkg/quant_app.js",
		"pkg/quant_app.js",
		"text/javascript; charset=utf-8",
	),
	(
		"/pkg/quant_app_bg.wasm",
		"pkg/quant_app_bg.wasm",
		"application/wasm",
	),
];

const POLICY: &str = concat!(
	"default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; ",
	"style-src 'self'; img-src 'self'; connect-src 'self'; base-uri 'none'; ",
	"worker-src 'none'; form-action 'none'; frame-ancestors 'none'",
);

pub(super) fn router(assets: &Path, vault: &Path, address: SocketAddr) -> io::Result<Router> {
	let build = Build::open(assets)?;
	build.require_disjoint_vault(vault)?;

	// Read the complete allowlist before opening the listener to requests.
	// URL parameters never reach the file system.
	let mut router = Router::new();
	for &(route, file, mime) in FILES {
		let body = Bytes::from(build.read(Path::new(file))?);
		router = router.route(
			route,
			get(move || async move { ([(header::CONTENT_TYPE, mime)], body) }),
		);
	}

	let host = if address.port() == 80 {
		address.ip().to_string()
	} else {
		address.to_string()
	};
	Ok(
		router.route_layer(middleware::from_fn(move |request, next| {
			boundary(host.clone(), request, next)
		})),
	)
}

async fn boundary(host: String, request: Request, next: Next) -> Response {
	let mut hosts = request.headers().get_all(header::HOST).iter();
	let valid_host = hosts.next().is_some_and(|value| value == host.as_str())
		&& hosts.next().is_none()
		&& request
			.uri()
			.authority()
			.is_none_or(|authority| authority.as_str() == host);
	let mut response = if valid_host && request.uri().query().is_none() {
		next.run(request).await
	} else {
		StatusCode::FORBIDDEN.into_response()
	};

	let headers = response.headers_mut();
	for (name, value) in [
		(header::CONTENT_SECURITY_POLICY, POLICY),
		(header::CACHE_CONTROL, "no-store"),
		// `no-referrer` makes WebKit send a null Origin for same-origin POSTs.
		(header::REFERRER_POLICY, "same-origin"),
		(header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
		(
			HeaderName::from_static("cross-origin-resource-policy"),
			"same-origin",
		),
	] {
		headers.insert(name, HeaderValue::from_static(value));
	}
	response
}

#[cfg(test)]
mod tests {
	use std::fs;
	use std::os::unix::fs::symlink;

	use super::*;

	fn assert_overlapping(build: &Path, vault: &Path) {
		let error = router(build, vault, "127.0.0.1:7718".parse().unwrap()).unwrap_err();
		assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
		assert!(error.to_string().contains("must be separate"));
	}

	#[test]
	fn rejects_equal_and_nested_build_and_vault_directories() {
		let fixture = tempfile::tempdir().unwrap();
		let parent = fixture.path();
		let child = parent.join("child");
		fs::create_dir(&child).unwrap();
		let alias = child.join("alias");
		symlink(parent, &alias).unwrap();

		for (build, vault) in [
			(parent, parent),
			(parent, &child),
			(&child, parent),
			(&alias, &child),
		] {
			assert_overlapping(build, vault);
		}
	}

	#[test]
	fn accepts_distinct_sibling_directories() {
		let fixture = tempfile::tempdir().unwrap();
		let build = fixture.path().join("build");
		let vault = fixture.path().join("vault");
		fs::create_dir(&vault).unwrap();

		for &(_, file, _) in FILES {
			let path = build.join(file);
			fs::create_dir_all(path.parent().unwrap()).unwrap();
			fs::write(path, b"fixture").unwrap();
		}

		assert!(router(&build, &vault, "127.0.0.1:7718".parse().unwrap()).is_ok());
	}

	#[test]
	fn rejects_overlap_across_case_equivalent_spellings() {
		let fixture = tempfile::tempdir().unwrap();
		let parent = fixture.path().join("parent");
		let alias = fixture.path().join("PARENT");
		let child = parent.join("child");
		fs::create_dir_all(&child).unwrap();

		if !alias.try_exists().unwrap() {
			return;
		}

		assert_overlapping(&alias, &parent);
		assert_overlapping(&alias, &child);
		assert_overlapping(&child, &alias);
	}
}

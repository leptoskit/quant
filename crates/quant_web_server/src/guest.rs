//! Serve the product build's entry point and its exact local resources.

use std::fs;
use std::io;
use std::net::SocketAddr;
use std::os::unix::fs::MetadataExt;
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
	let assets = assets.canonicalize()?;
	let vault = vault.canonicalize()?;
	if assets.starts_with(&vault) || vault.starts_with(&assets) {
		return Err(io::Error::new(
			io::ErrorKind::InvalidInput,
			"the product build and vault directories must be separate",
		));
	}

	// Read the complete allowlist before opening the listener to requests.
	// URL parameters never reach the file system.
	let mut router = Router::new();
	for &(route, file, mime) in FILES {
		let path = assets.join(file);
		let body = read_asset(&path).map_err(|error| {
			io::Error::new(error.kind(), format!("{}: {error}", path.display()))
		})?;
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

fn read_asset(path: &Path) -> io::Result<Bytes> {
	if path.canonicalize()? != path {
		return Err(io::Error::new(
			io::ErrorKind::InvalidInput,
			"symbolic links cannot be served as product assets",
		));
	}

	let metadata = fs::metadata(path)?;
	if !metadata.is_file() || metadata.nlink() != 1 {
		return Err(io::Error::new(
			io::ErrorKind::InvalidInput,
			"product assets must be regular files without hard links",
		));
	}

	fs::read(path).map(Bytes::from)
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
		(header::REFERRER_POLICY, "no-referrer"),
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
	use std::os::unix::fs::symlink;

	use super::*;

	#[test]
	fn rejects_links_to_files_outside_the_build() {
		let fixture = tempfile::tempdir().unwrap();
		let root = fixture.path().canonicalize().unwrap();
		let vault_file = root.join("quant.db");
		let assets = root.join("web");
		fs::create_dir(&assets).unwrap();
		fs::write(&vault_file, "vault fixture").unwrap();
		let index = assets.join("index.html");

		symlink(&vault_file, &index).unwrap();
		assert_eq!(
			read_asset(&index).unwrap_err().kind(),
			io::ErrorKind::InvalidInput
		);
		fs::remove_file(&index).unwrap();
		fs::hard_link(&vault_file, &index).unwrap();
		assert_eq!(
			read_asset(&index).unwrap_err().kind(),
			io::ErrorKind::InvalidInput
		);
	}

	#[test]
	fn rejects_overlapping_build_and_vault_paths() {
		let fixture = tempfile::tempdir().unwrap();
		let vault = fixture.path().join("vault");
		fs::create_dir(&vault).unwrap();
		let error = router(fixture.path(), &vault, "127.0.0.1:7718".parse().unwrap()).unwrap_err();
		assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
	}
}

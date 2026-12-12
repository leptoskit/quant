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
mod snippets;

use assets::Build;
use snippets::Import;

const JAVASCRIPT: &str = "text/javascript; charset=utf-8";
const WASM: &str = "pkg/quant_app_bg.wasm";

const FILES: &[(&str, &str, &str)] = &[
	("/", "index.html", "text/html; charset=utf-8"),
	("/owner.css", "owner.css", "text/css; charset=utf-8"),
	("/owner.js", "owner.js", JAVASCRIPT),
	("/assets/splash.svg", "assets/splash.svg", "image/svg+xml"),
	("/pkg/quant_app.js", "pkg/quant_app.js", JAVASCRIPT),
	("/pkg/quant_app_bg.wasm", WASM, "application/wasm"),
];

struct Asset {
	route: String,
	body: Bytes,
	mime: &'static str,
}

const POLICY: &str = concat!(
	"default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; ",
	"style-src 'self'; img-src 'self'; connect-src 'self'; base-uri 'none'; ",
	"worker-src 'none'; form-action 'none'; frame-ancestors 'none'",
);

pub(super) fn router(assets: &Path, vault: &Path, address: SocketAddr) -> io::Result<Router> {
	let build = Build::open(assets)?;
	build.require_disjoint_vault(vault)?;

	// Read the complete allowlist before opening the listener to requests.
	// URL parameters never reach the file system. The generated wasm names
	// the local JavaScript modules its glue imports; those exact files join
	// the allowlist, and nothing else under pkg/snippets is opened.
	let wasm = Bytes::from(build.read(Path::new(WASM))?);
	let mut served = Vec::with_capacity(FILES.len());

	for &(route, file, mime) in FILES {
		let body = if file == WASM {
			wasm.clone()
		} else {
			Bytes::from(build.read(Path::new(file))?)
		};

		served.push(Asset {
			route: route.to_owned(),
			body,
			mime,
		});
	}

	for Import { file, route } in snippets::required(&wasm)? {
		let body = Bytes::from(build.read(&file).map_err(|error| {
			io::Error::new(
				error.kind(),
				format!("{}: imported by {WASM}: {error}", file.display()),
			)
		})?);

		served.push(Asset {
			route,
			body,
			mime: JAVASCRIPT,
		});
	}

	let mut router = Router::new();

	for Asset { route, body, mime } in served {
		router = router.route(
			&route,
			get(move || {
				let body = body.clone();

				async move { ([(header::CONTENT_TYPE, mime)], body) }
			}),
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

	use tokio::io::AsyncReadExt;
	use tokio::io::AsyncWriteExt;

	use super::snippets::fixture::wasm as fixture_wasm;
	use super::*;

	const SNIPPET: &str = "pkg/snippets/leptoskit_web-0c938b5ee1188aa1/inline0.js";
	const SNIPPET_ROUTE: &str = "/pkg/snippets/leptoskit_web-0c938b5ee1188aa1/inline0.js";
	const ADJACENT: &str = "pkg/snippets/leptoskit_web-0c938b5ee1188aa1/inline1.js";
	const ADJACENT_ROUTE: &str = "/pkg/snippets/leptoskit_web-0c938b5ee1188aa1/inline1.js";

	struct Response {
		status: u16,
		content_type: Option<String>,
		body: Vec<u8>,
	}

	fn write_build(build: &Path, wasm: &[u8]) {
		for &(_, file, _) in FILES {
			let path = build.join(file);
			fs::create_dir_all(path.parent().unwrap()).unwrap();
			fs::write(path, b"fixture").unwrap();
		}

		fs::write(build.join(WASM), wasm).unwrap();
	}

	fn write_file(build: &Path, file: &str, body: &[u8]) {
		let path = build.join(file);
		fs::create_dir_all(path.parent().unwrap()).unwrap();
		fs::write(path, body).unwrap();
	}

	async fn get(build: &Path, vault: &Path, route: &str) -> Response {
		let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
		let address = listener.local_addr().unwrap();
		let app = router(build, vault, address).unwrap();
		let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
		let serving = tokio::spawn(async move {
			axum::serve(listener, app)
				.with_graceful_shutdown(async {
					let _ = stopped.await;
				})
				.await
				.unwrap();
		});
		let mut stream = tokio::net::TcpStream::connect(address).await.unwrap();
		let request =
			format!("GET {route} HTTP/1.1\r\nHost: {address}\r\nConnection: close\r\n\r\n");
		stream.write_all(request.as_bytes()).await.unwrap();
		let mut raw = Vec::new();
		stream.read_to_end(&mut raw).await.unwrap();
		let _ = stop.send(());
		serving.await.unwrap();

		let split = raw
			.windows(4)
			.position(|window| window == b"\r\n\r\n")
			.unwrap();
		let head = String::from_utf8_lossy(&raw[..split]);
		let status = head.split_whitespace().nth(1).unwrap().parse().unwrap();
		let content_type = head.lines().find_map(|line| {
			let (name, value) = line.split_once(':')?;
			name.eq_ignore_ascii_case("content-type")
				.then(|| value.trim().to_owned())
		});

		Response {
			status,
			content_type,
			body: raw[split + 4..].to_vec(),
		}
	}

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
		write_build(&build, &fixture_wasm(&[]));

		assert!(router(&build, &vault, "127.0.0.1:7718".parse().unwrap()).is_ok());
	}

	#[tokio::test]
	async fn serves_only_the_generated_modules_the_wasm_imports() {
		let fixture = tempfile::tempdir().unwrap();
		let build = fixture.path().join("build");
		let vault = fixture.path().join("vault");
		fs::create_dir(&vault).unwrap();
		write_build(
			&build,
			&fixture_wasm(&[
				"./quant_app_bg.js",
				"./snippets/leptoskit_web-0c938b5ee1188aa1/inline0.js",
			]),
		);
		write_file(&build, SNIPPET, b"export const reveal = () => {};");
		write_file(&build, ADJACENT, b"export const other = () => {};");
		write_file(&build, "index.html", b"<html></html>");

		let allowed = get(&build, &vault, SNIPPET_ROUTE).await;
		assert_eq!(allowed.status, 200);
		assert_eq!(
			allowed.content_type.as_deref(),
			Some("text/javascript; charset=utf-8")
		);
		assert_eq!(allowed.body, b"export const reveal = () => {};");

		for route in [ADJACENT_ROUTE, "/pkg/snippets/missing/inline0.js"] {
			assert_eq!(get(&build, &vault, route).await.status, 404, "{route}");
		}

		assert_eq!(get(&build, &vault, "/pkg/quant_app.js").await.status, 200);
		assert_eq!(
			get(&build, &vault, "/pkg/quant_app_bg.wasm").await.status,
			200
		);
	}

	#[tokio::test]
	async fn a_build_without_snippets_serves_the_fixed_assets_only() {
		let fixture = tempfile::tempdir().unwrap();
		let build = fixture.path().join("build");
		let vault = fixture.path().join("vault");
		fs::create_dir(&vault).unwrap();
		write_build(&build, &fixture_wasm(&["./quant_app_bg.js"]));

		assert_eq!(get(&build, &vault, "/").await.status, 200);
		assert_eq!(get(&build, &vault, SNIPPET_ROUTE).await.status, 404);
	}

	#[test]
	fn fails_startup_when_a_generated_module_is_missing() {
		let fixture = tempfile::tempdir().unwrap();
		let build = fixture.path().join("build");
		let vault = fixture.path().join("vault");
		fs::create_dir(&vault).unwrap();
		write_build(
			&build,
			&fixture_wasm(&["./snippets/leptoskit_web-0c938b5ee1188aa1/inline0.js"]),
		);

		let error = router(&build, &vault, "127.0.0.1:7718".parse().unwrap()).unwrap_err();
		assert_eq!(error.kind(), io::ErrorKind::NotFound);
		assert!(error.to_string().contains(SNIPPET), "{error}");
	}

	#[test]
	fn fails_startup_on_a_malformed_or_escaped_module() {
		let fixture = tempfile::tempdir().unwrap();
		let vault = fixture.path().join("vault");
		fs::create_dir(&vault).unwrap();

		let malformed = fixture.path().join("malformed");
		write_build(&malformed, b"not wasm");
		let error = router(&malformed, &vault, "127.0.0.1:7718".parse().unwrap()).unwrap_err();
		assert_eq!(error.kind(), io::ErrorKind::InvalidData);

		let escaped = fixture.path().join("escaped");
		write_build(&escaped, &fixture_wasm(&["./snippets/../../quant.db"]));
		let error = router(&escaped, &vault, "127.0.0.1:7718".parse().unwrap()).unwrap_err();
		assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
	}

	#[test]
	fn a_generated_module_still_follows_the_build_file_rules() {
		let fixture = tempfile::tempdir().unwrap();
		let build = fixture.path().join("build");
		let vault = fixture.path().join("vault");
		fs::create_dir(&vault).unwrap();
		write_build(
			&build,
			&fixture_wasm(&["./snippets/leptoskit_web-0c938b5ee1188aa1/inline0.js"]),
		);
		let outside = fixture.path().join("outside.js");
		fs::write(&outside, b"export const outside = true;").unwrap();
		let snippet = build.join(SNIPPET);
		fs::create_dir_all(snippet.parent().unwrap()).unwrap();
		symlink(&outside, snippet).unwrap();

		let error = router(&build, &vault, "127.0.0.1:7718".parse().unwrap()).unwrap_err();
		assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
		assert!(error.to_string().contains(SNIPPET), "{error}");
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

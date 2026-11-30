use std::fs;
use std::time::Duration;
use std::time::SystemTime;

use leptoskit::server::axum::http::HeaderName;

use super::*;

#[tokio::test]
async fn page_validator_matches_the_selected_bytes() {
	let html = Bytes::from("<p>Cached landing page</p>".repeat(32));
	let page = CachedPage::from_html(StatusCode::OK, HTML_CACHE_CONTROL, html.clone());
	let mut gzip_headers = HeaderMap::new();
	gzip_headers.insert(header::ACCEPT_ENCODING, ENCODING_GZIP);
	let mut identity_headers = HeaderMap::new();
	let identity = page.respond(&identity_headers);
	let gzip = page.respond(&gzip_headers);
	let identity_tag = identity.headers()[header::ETAG].clone();
	let gzip_tag = gzip.headers()[header::ETAG].clone();

	assert_eq!(
		identity.headers()[header::CACHE_CONTROL],
		"public, no-cache"
	);
	assert_eq!(gzip.headers()[header::VARY], "accept-encoding");
	assert_eq!(gzip.headers()[header::CONTENT_ENCODING], "gzip");
	assert_eq!(body(identity).await, html);
	let compressed = body(gzip).await;
	assert_eq!(identity_tag, format!("\"{}\"", blake3::hash(&html)));
	assert_eq!(gzip_tag, format!("\"{}\"", blake3::hash(&compressed)));
	assert_ne!(identity_tag, gzip_tag);

	identity_headers.insert(header::IF_NONE_MATCH, gzip_tag.clone());
	gzip_headers.insert(header::IF_NONE_MATCH, identity_tag.clone());
	assert_eq!(page.respond(&identity_headers).status(), StatusCode::OK);
	assert_eq!(page.respond(&gzip_headers).status(), StatusCode::OK);

	identity_headers.insert(header::IF_NONE_MATCH, identity_tag.clone());
	gzip_headers.insert(header::IF_NONE_MATCH, gzip_tag.clone());
	for (headers, tag) in [(identity_headers, identity_tag), (gzip_headers, gzip_tag)] {
		let response = page.respond(&headers);
		assert_eq!(response.status(), StatusCode::NOT_MODIFIED);
		assert_eq!(response.headers()[header::ETAG], tag);
		assert_eq!(
			response.headers()[header::CACHE_CONTROL],
			"public, no-cache"
		);
		assert_eq!(response.headers()[header::VARY], "accept-encoding");
		assert!(body(response).await.is_empty());
	}
}

#[test]
fn conditional_missing_page_stays_not_found() {
	let page = CachedPage::from_html(
		StatusCode::NOT_FOUND,
		NOT_FOUND_CACHE_CONTROL,
		Bytes::from_static(b"Missing page"),
	);
	let mut headers = HeaderMap::new();
	headers.insert(header::IF_NONE_MATCH, HeaderValue::from_static("*"));
	let response = page.respond(&headers);
	assert_eq!(response.status(), StatusCode::NOT_FOUND);
	assert!(!response.headers().contains_key(header::ETAG));
}

#[tokio::test]
async fn old_bundle_dates_do_not_hide_same_mtime_replacements() {
	let directory = tempfile::tempdir().expect("temporary bundle directory");
	let previous = leptoskit::server::static_files(directory.path());
	let current = package_router(directory.path());
	let modified = SystemTime::UNIX_EPOCH + Duration::from_secs(1_600_000_000);
	let script_a = b"export const build = 'a';";
	let script_b = b"export const build = 'b';";

	for encoding in ["identity", "gzip"] {
		let path = directory.path().join(if encoding == "gzip" {
			"app.js.gz"
		} else {
			"app.js"
		});
		let write_bundle = |script: &[u8]| {
			let bytes = if encoding == "gzip" {
				let mut gzip = GzEncoder::new(Vec::new(), Compression::fast());
				gzip.write_all(script).expect("compress bundle");
				gzip.finish().expect("finish gzip bundle")
			} else {
				script.to_vec()
			};
			let mut file = fs::File::create(&path).expect("create bundle");
			file.write_all(&bytes).expect("write bundle");
			file.set_modified(modified).expect("set identical mtime");
			assert_eq!(
				file.metadata()
					.expect("read metadata")
					.modified()
					.expect("mtime"),
				modified
			);
			bytes
		};
		let bytes_a = write_bundle(script_a);
		let stale = request(&previous, "/app.js", &[(header::ACCEPT_ENCODING, encoding)]).await;
		assert_eq!(stale.status(), StatusCode::OK);
		let last_modified = stale.headers()[header::LAST_MODIFIED].clone();
		assert_eq!(body(stale).await, bytes_a.as_slice());
		let bytes_b = write_bundle(script_b);

		let headers = [
			(header::ACCEPT_ENCODING, encoding),
			(
				header::IF_MODIFIED_SINCE,
				last_modified.to_str().expect("ASCII date"),
			),
		];
		let response = request(&current, "/app.js", &headers).await;
		assert_eq!(response.status(), StatusCode::OK);
		assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
		assert_eq!(response.headers()[header::VARY], "accept-encoding");
		assert!(!response.headers().contains_key(header::LAST_MODIFIED));
		assert!(!response.headers().contains_key(header::ETAG));
		assert_eq!(
			response.headers().get(header::CONTENT_ENCODING),
			(encoding == "gzip").then_some(&ENCODING_GZIP)
		);
		assert_eq!(body(response).await, bytes_b.as_slice());
	}

	let missing = request(&current, "/missing.js", &[(header::IF_NONE_MATCH, "*")]).await;
	assert_eq!(missing.status(), StatusCode::NOT_FOUND);
}

async fn request(app: &Router, path: &str, headers: &[(HeaderName, &str)]) -> Response {
	let mut request = Request::builder().uri(path);
	for (name, value) in headers {
		request = request.header(name, *value);
	}
	app.clone()
		.oneshot(request.body(Body::empty()).expect("valid request"))
		.await
		.expect("file router is infallible")
}

async fn body(response: Response) -> Bytes {
	to_bytes(response.into_body(), MAX_PRERENDER_BYTES)
		.await
		.expect("read response body")
}

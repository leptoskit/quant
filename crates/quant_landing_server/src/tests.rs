use std::fs;
use std::time::Duration;
use std::time::SystemTime;

use leptoskit::server::tower::ServiceExt;

use super::*;

type RequestHeaders<'a> = &'a [(HeaderName, &'a str)];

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
async fn package_get_and_head_honor_entity_tag_preconditions() {
	let directory = tempfile::tempdir().expect("temporary bundle directory");
	fs::write(directory.path().join("app.js"), b"bundle").expect("write bundle");
	let app = package_router(directory.path());
	let cases: &[(&str, RequestHeaders<'_>, StatusCode)] = &[
		("/app.js", &[], StatusCode::OK),
		("/app.js", &[(header::IF_MATCH, "*")], StatusCode::OK),
		(
			"/app.js",
			&[(header::IF_MATCH, "\"old\", W/\"other\"")],
			StatusCode::PRECONDITION_FAILED,
		),
		(
			"/app.js",
			&[(header::IF_NONE_MATCH, "\"old\"")],
			StatusCode::OK,
		),
		(
			"/app.js",
			&[(header::IF_MATCH, "*"), (header::IF_NONE_MATCH, "*")],
			StatusCode::NOT_MODIFIED,
		),
		(
			"/app.js",
			&[(header::IF_MATCH, "\"old\""), (header::IF_NONE_MATCH, "*")],
			StatusCode::PRECONDITION_FAILED,
		),
		(
			"/missing.js",
			&[(header::IF_MATCH, "\"old\"")],
			StatusCode::NOT_FOUND,
		),
		(
			"/missing.js",
			&[(header::IF_NONE_MATCH, "*")],
			StatusCode::NOT_FOUND,
		),
	];

	for method in [Method::GET, Method::HEAD] {
		for &(path, headers, status) in cases {
			let response = request(&app, method.clone(), path, headers).await;
			assert_eq!(response.status(), status, "{method} {path} {headers:?}");
			assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
			assert_eq!(response.headers()[header::VARY], "accept-encoding");
			assert!(!response.headers().contains_key(header::LAST_MODIFIED));
			assert!(!response.headers().contains_key(header::ETAG));

			if status == StatusCode::OK {
				assert_eq!(response.headers()[header::CONTENT_LENGTH], "6");
			}

			if method == Method::GET && status == StatusCode::OK {
				assert_eq!(body(response).await, b"bundle".as_slice());
			} else if method == Method::HEAD || status != StatusCode::NOT_FOUND {
				assert!(
					body(response).await.is_empty(),
					"{method} {path} {headers:?}"
				);
			}
		}
	}
}

#[tokio::test]
async fn package_ranges_follow_preconditions() {
	let directory = tempfile::tempdir().expect("temporary bundle directory");
	fs::write(directory.path().join("app.js"), b"bundle").expect("write bundle");
	let app = package_router(directory.path());

	let partial = request(
		&app,
		Method::GET,
		"/app.js",
		&[(header::RANGE, "bytes=1-3"), (header::IF_MATCH, "*")],
	)
	.await;
	assert_eq!(partial.status(), StatusCode::PARTIAL_CONTENT);
	assert_eq!(partial.headers()[header::CONTENT_RANGE], "bytes 1-3/6");
	assert_eq!(partial.headers()[header::CACHE_CONTROL], "no-store");
	assert_eq!(body(partial).await, b"und".as_slice());

	let full = request(
		&app,
		Method::GET,
		"/app.js",
		&[(header::RANGE, "bytes=1-3"), (header::IF_RANGE, "\"old\"")],
	)
	.await;
	assert_eq!(full.status(), StatusCode::OK);
	assert!(!full.headers().contains_key(header::CONTENT_RANGE));
	assert_eq!(body(full).await, b"bundle".as_slice());

	let outside_bundle = "bytes=10-12";
	let unsatisfiable = request(
		&app,
		Method::GET,
		"/app.js",
		&[(header::RANGE, outside_bundle)],
	)
	.await;
	assert_eq!(unsatisfiable.status(), StatusCode::RANGE_NOT_SATISFIABLE);

	let conditional = request(
		&app,
		Method::GET,
		"/app.js",
		&[
			(header::RANGE, outside_bundle),
			(header::IF_NONE_MATCH, "*"),
		],
	)
	.await;
	assert_eq!(conditional.status(), StatusCode::NOT_MODIFIED);
	assert!(!conditional.headers().contains_key(header::CONTENT_RANGE));
	assert!(body(conditional).await.is_empty());

	let head = request(
		&app,
		Method::HEAD,
		"/app.js",
		&[(header::RANGE, outside_bundle)],
	)
	.await;
	assert_eq!(head.status(), StatusCode::OK);
	assert_eq!(head.headers()[header::CONTENT_LENGTH], "6");
	assert!(body(head).await.is_empty());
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
		let stale = request(
			&previous,
			Method::GET,
			"/app.js",
			&[(header::ACCEPT_ENCODING, encoding)],
		)
		.await;
		assert_eq!(stale.status(), StatusCode::OK);
		let last_modified = stale.headers()[header::LAST_MODIFIED].clone();
		assert_eq!(body(stale).await, bytes_a.as_slice());
		let bytes_b = write_bundle(script_b);

		let date = last_modified.to_str().expect("ASCII date");
		let conditions: &[RequestHeaders<'_>] = &[
			&[(header::IF_MODIFIED_SINCE, date)],
			&[(header::IF_UNMODIFIED_SINCE, "Sat, 29 Oct 1994 19:43:31 GMT")],
			&[(header::RANGE, "bytes=0-3"), (header::IF_RANGE, date)],
		];

		for condition in conditions {
			let mut headers = vec![(header::ACCEPT_ENCODING, encoding)];
			headers.extend_from_slice(condition);
			let response = request(&current, Method::GET, "/app.js", &headers).await;
			assert_eq!(response.status(), StatusCode::OK, "{headers:?}");
			assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
			assert_eq!(response.headers()[header::VARY], "accept-encoding");
			assert!(!response.headers().contains_key(header::LAST_MODIFIED));
			assert!(!response.headers().contains_key(header::ETAG));
			assert!(!response.headers().contains_key(header::CONTENT_RANGE));
			assert_eq!(
				response.headers().get(header::CONTENT_ENCODING),
				(encoding == "gzip").then_some(&ENCODING_GZIP)
			);
			assert_eq!(body(response).await, bytes_b.as_slice());
		}
	}
}

async fn request(
	app: &Router,
	method: Method,
	path: &str,
	headers: RequestHeaders<'_>,
) -> Response {
	let mut request = Request::builder().method(method).uri(path);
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

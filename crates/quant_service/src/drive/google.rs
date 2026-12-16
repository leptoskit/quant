//! Installed-app OAuth and Drive v3. Never surface request URLs or provider
//! bodies.
use std::path::Path;
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use reqwest::Client;
use reqwest::RequestBuilder;
use reqwest::Response;
use reqwest::Url;
use serde_json::Value;
use serde_json::json;
use sha2::Digest;
use sha2::Sha256;
use tokio::io::AsyncReadExt;
use tokio::io::AsyncWriteExt;
use zeroize::Zeroizing;

use super::Result;

const SCOPE: &str = "https://www.googleapis.com/auth/drive.file";
const API: &str = "https://www.googleapis.com/drive/v3";
const UPLOAD: &str = "https://www.googleapis.com/upload/drive/v3/files";
const FAILED: &str = "Drive request failed. Check connectivity, quota and access, then retry.";
const AUTH: &str = "Could not authorize Drive. Disconnect and try again.";
const SETUP: &str =
	"Set QUANT_DRIVE_CLIENT to a Google Desktop client JSON file and restart whelmo.";
const CHUNK: usize = 4 * 1024 * 1024;

pub(super) fn nonce() -> Result<String> {
	let mut bytes = [0; 32];
	getrandom::fill(&mut bytes).map_err(|_| AUTH)?;
	Ok(URL_SAFE_NO_PAD.encode(bytes))
}

fn callback(line: &str, state: &str) -> Result<String> {
	let url = Url::parse(&format!(
		"http://127.0.0.1/{}",
		line.strip_prefix("GET /")
			.and_then(|s| s.split_once(' '))
			.ok_or(AUTH)?
			.0
	))
	.map_err(|_| AUTH)?;
	let mut states = url.query_pairs().filter(|(k, _)| k == "state");
	let mut codes = url.query_pairs().filter(|(k, _)| k == "code");
	if url.path() != "/"
		|| url.query_pairs().any(|(k, _)| k == "error")
		|| states.next().is_none_or(|(_, v)| v != state)
		|| states.next().is_some()
	{
		return Err(AUTH);
	}
	let (_, code) = codes.next().ok_or(AUTH)?;
	if code.is_empty() || codes.next().is_some() {
		return Err(AUTH);
	}
	Ok(code.into_owned())
}

async fn exchange_request(
	http: &Client,
	path: Option<&Path>,
	open: impl FnOnce(&str),
) -> Result<RequestBuilder> {
	let path = path.ok_or(SETUP)?;
	let config: Value =
		serde_json::from_slice(&std::fs::read(path).map_err(|_| SETUP)?).map_err(|_| SETUP)?;
	let client = &config["installed"];
	let field = |key: &str| {
		client[key]
			.as_str()
			.filter(|s| !s.trim().is_empty())
			.ok_or(SETUP)
	};
	let id = field("client_id")?;
	let secret = field("client_secret")?;
	let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
		.await
		.map_err(|_| AUTH)?;
	let redirect = format!("http://{}/", listener.local_addr().map_err(|_| AUTH)?);
	let state = nonce()?;
	let verifier = nonce()?;
	let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
	let url = Url::parse_with_params(
		"https://accounts.google.com/o/oauth2/v2/auth",
		[
			("client_id", id),
			("redirect_uri", &redirect),
			("response_type", "code"),
			("scope", SCOPE),
			("state", &state),
			("code_challenge", &challenge),
			("code_challenge_method", "S256"),
			("access_type", "online"),
			("prompt", "select_account"),
		],
	)
	.map_err(|_| AUTH)?;
	open(url.as_str());
	let (socket, _) = listener.accept().await.map_err(|_| AUTH)?;
	let mut request = Vec::new();
	let mut input = tokio::io::BufReader::new(socket.take(8192));
	tokio::io::AsyncBufReadExt::read_until(&mut input, b'\n', &mut request)
		.await
		.map_err(|_| AUTH)?;
	let code = callback(std::str::from_utf8(&request).map_err(|_| AUTH)?, &state)?;
	let confirmation = b"HTTP/1.1 200 OK\r\nCache-Control: no-store\r\nContent-Type: text/plain\r\nConnection: close\r\n\r\nReturn to whelmo to check connection status.";
	let _ = input
		.into_inner()
		.into_inner()
		.write_all(confirmation)
		.await;
	let endpoint = http.post("https://oauth2.googleapis.com/token");
	Ok(endpoint.form(&[
		("client_id", id),
		("client_secret", secret),
		("redirect_uri", &redirect),
		("code", &code),
		("grant_type", "authorization_code"),
		("code_verifier", &verifier),
	]))
}

fn access_token(data: &Value) -> Result<String> {
	if data["scope"] != SCOPE {
		return Err(AUTH);
	}
	data["access_token"]
		.as_str()
		.filter(|s| !s.trim().is_empty())
		.map(str::to_owned)
		.ok_or(AUTH)
}

async fn authorize(http: &Client) -> Result<String> {
	let path = std::env::var_os("QUANT_DRIVE_CLIENT");
	let config = path.as_deref().map(Path::new);
	let request = exchange_request(http, config, crate::desktop::open_url).await?;
	let response = request.send().await.map_err(|_| AUTH)?;
	if !response.status().is_success() {
		return Err(AUTH);
	}
	let data = response.json::<Value>().await.map_err(|_| AUTH)?;
	access_token(&data)
}

pub(super) struct Google {
	http: Client,
	token: Zeroizing<String>,
	pub account: String,
	#[cfg(test)]
	pub mock: Option<Box<dyn Fn(reqwest::Request) -> Response + Send + Sync>>,
}

impl Google {
	pub async fn connect() -> Result<Self> {
		let http = Client::builder()
			.https_only(true)
			.redirect(reqwest::redirect::Policy::none())
			.no_proxy()
			.timeout(Duration::from_secs(60))
			.build()
			.map_err(|_| FAILED)?;
		let token = Zeroizing::new(
			tokio::time::timeout(Duration::from_secs(180), authorize(&http))
				.await
				.map_err(|_| AUTH)??,
		);
		let mut g = Self {
			http,
			token,
			account: String::new(),
			#[cfg(test)]
			mock: None,
		};
		let about = g
			.json(g.http.get(format!("{API}/about?fields=user(permissionId)")))
			.await?;
		let account = about["user"]["permissionId"]
			.as_str()
			.filter(|id| !id.is_empty())
			.ok_or(AUTH)?
			.to_owned();
		g.account = account;
		Ok(g)
	}

	async fn send(&self, request: RequestBuilder) -> Result<Response> {
		#[cfg(test)]
		if let Some(mock) = &self.mock {
			return Self::checked(mock(request.build().unwrap()));
		}
		let reply = request
			.bearer_auth(self.token.as_str())
			.send()
			.await
			.map_err(|_| FAILED)?;
		Self::checked(reply)
	}

	fn checked(reply: Response) -> Result<Response> {
		match reply.status().as_u16() {
			401 => Err(AUTH),
			403 => Err("Drive denied access. Check quota and permissions."),
			429 => Err("Drive is busy. Try again later."),
			_ => Ok(reply),
		}
	}

	async fn json(&self, request: RequestBuilder) -> Result<Value> {
		let reply = self.send(request).await?;
		if !reply.status().is_success() {
			return Err(FAILED);
		}
		reply.json().await.map_err(|_| FAILED)
	}

	pub async fn allocate(&self) -> Result<String> {
		let data = self
			.json(self.http.get(format!("{API}/files/generateIds")))
			.await?;
		Ok(data["ids"][0].as_str().ok_or(FAILED)?.to_owned())
	}

	pub async fn get(&self, id: &str) -> Result<Option<Value>> {
		let response = self
			.send(self.http.get(format!("{API}/files/{id}")).query(&[(
				"fields",
				"id,name,ownedByMe,shared,trashed,parents,mimeType,appProperties,version,size,\
				 sha256Checksum",
			)]))
			.await?;
		if response.status().as_u16() == 404 {
			return Ok(None);
		}
		if !response.status().is_success() {
			return Err(FAILED);
		}
		Ok(Some(response.json().await.map_err(|_| FAILED)?))
	}

	pub async fn folder(&self, metadata: &Value) -> Result<()> {
		self.json(self.http.post(format!("{API}/files")).json(metadata))
			.await?;
		Ok(())
	}

	pub async fn trash(&self, id: &str) -> Result<()> {
		let data = self
			.json(
				self.http
					.patch(format!("{API}/files/{id}?fields=id,trashed"))
					.json(&json!({"trashed":true})),
			)
			.await?;
		if data["id"] != id || data["trashed"] != true {
			return Err(FAILED);
		}
		Ok(())
	}

	pub async fn upload(&self, meta: &Value, bytes: &[u8]) -> Result<()> {
		let mime = meta["mimeType"].as_str().ok_or(FAILED)?;
		let start = self
			.send(
				self.http
					.post(format!("{UPLOAD}?uploadType=resumable"))
					.json(meta)
					.header("X-Upload-Content-Type", mime)
					.header("X-Upload-Content-Length", bytes.len()),
			)
			.await?;
		if !start.status().is_success() {
			return Err(FAILED);
		}
		let session = start
			.headers()
			.get("Location")
			.and_then(|s| s.to_str().ok())
			.ok_or(FAILED)?;
		if !session.starts_with(&format!("{UPLOAD}?")) {
			return Err(FAILED);
		}
		let mut offset = 0;
		let mut retries = 0;
		while offset < bytes.len() {
			let end = (offset + CHUNK).min(bytes.len());
			let sent = self
				.send(
					self.http
						.put(session)
						.header("Content-Type", mime)
						.header(
							"Content-Range",
							format!("bytes {offset}-{}/{}", end - 1, bytes.len()),
						)
						.body(bytes[offset..end].to_vec()),
				)
				.await;
			// Probe the server's committed prefix before replaying an uncertain
			// PUT.
			let reply = match sent {
				Ok(r) if !r.status().is_server_error() => r,
				Err(e) if e != FAILED => return Err(e),
				_ if retries < 2 => {
					retries += 1;
					tokio::time::sleep(Duration::from_secs(retries)).await;
					self.send(
						self.http
							.put(session)
							.header("Content-Length", 0)
							.header("Content-Range", format!("bytes */{}", bytes.len())),
					)
					.await?
				}
				_ => return Err(FAILED),
			};
			if reply.status().is_success() {
				let obj = reply.json::<Value>().await.map_err(|_| FAILED)?;
				return if obj["id"] == meta["id"] {
					Ok(())
				} else {
					Err(FAILED)
				};
			}
			if reply.status().as_u16() != 308 {
				return Err(FAILED);
			}
			let range = reply
				.headers()
				.get("Range")
				.map(|v| v.to_str().map_err(|_| FAILED))
				.transpose()?;
			let next = acknowledged(range, end)?;
			if next < offset || (next == offset && retries == 0) {
				return Err(FAILED);
			}
			if next > offset {
				retries = 0;
			} else {
				retries += 1;
				if retries > 3 {
					return Err(FAILED);
				}
			}
			offset = next;
		}
		Err(FAILED)
	}
}

fn acknowledged(range: Option<&str>, end: usize) -> Result<usize> {
	let Some(range) = range else { return Ok(0) };
	range
		.strip_prefix("bytes=0-")
		.and_then(|n| n.parse::<usize>().ok())
		.and_then(|n| n.checked_add(1))
		.filter(|n| *n <= end)
		.ok_or(FAILED)
}

#[cfg(test)]
mod tests {
	use super::*;

	#[tokio::test]
	async fn first_run_requires_desktop_configuration_before_opening_browser() {
		let http = Client::new();
		let dir = tempfile::tempdir().unwrap();
		let path = dir.path().join("client.json");
		let config = json!({"installed":{"client_id":"","client_secret":"fixture"}});
		std::fs::write(&path, config.to_string()).unwrap();
		for source in [None, Some(path.as_path())] {
			let result = exchange_request(&http, source, |_| panic!("browser")).await;
			assert!(matches!(result, Err(SETUP)));
		}
	}

	#[tokio::test]
	async fn first_run_loopback_binds_consent_to_the_pkce_exchange() {
		let dir = tempfile::tempdir().unwrap();
		let path = dir.path().join("client.json");
		let config = json!({"installed":{"client_id":"test-app","client_secret":"fixture"}});
		std::fs::write(&path, config.to_string()).unwrap();
		let http = Client::new();
		let (tx, rx) = tokio::sync::oneshot::channel();
		let request = exchange_request(&http, Some(&path), |url| {
			tx.send(Url::parse(url).unwrap()).unwrap();
		});
		let browser = async {
			let url = rx.await.unwrap();
			assert_eq!(url.scheme(), "https");
			assert_eq!(url.host_str(), Some("accounts.google.com"));
			assert_eq!(url.path(), "/o/oauth2/v2/auth");
			let fields: std::collections::HashMap<_, _> = url.query_pairs().collect();
			assert_eq!(fields["client_id"], "test-app");
			assert_eq!(fields["scope"], SCOPE);
			assert_eq!(fields["access_type"], "online");
			assert_eq!(fields["code_challenge_method"], "S256");
			assert!(!fields.contains_key("client_secret"));
			assert!(!fields.contains_key("code_verifier"));
			let redirect = Url::parse(&fields["redirect_uri"]).unwrap();
			assert_eq!(redirect.scheme(), "http");
			assert_eq!(redirect.host_str(), Some("127.0.0.1"));
			let address = ("127.0.0.1", redirect.port().unwrap());
			let mut socket = tokio::net::TcpStream::connect(address).await.unwrap();
			let state = &fields["state"];
			assert!(!state.is_empty());
			let line = format!("GET /?state={state}&code=a%2Bb HTTP/1.1\r\n\r\n");
			socket.write_all(line.as_bytes()).await.unwrap();
			let mut response = String::new();
			socket.read_to_string(&mut response).await.unwrap();
			assert!(response.starts_with("HTTP/1.1 200 OK"));
			assert!(!response.contains(state.as_ref()));
			(redirect, fields["code_challenge"].to_string())
		};
		// Build and inspect the token request without ever sending it.
		let run = async { tokio::join!(request, browser) };
		let limit = Duration::from_secs(10);
		let (exchange, (redirect, challenge)) = tokio::time::timeout(limit, run).await.unwrap();
		let req = exchange.unwrap().build().unwrap();
		assert_eq!(req.url().as_str(), "https://oauth2.googleapis.com/token");
		assert_eq!(req.method().as_str(), "POST");
		let body = req.body().unwrap().as_bytes().unwrap();
		let mut form = req.url().clone();
		form.set_query(Some(std::str::from_utf8(body).unwrap()));
		let fields: std::collections::HashMap<_, _> = form.query_pairs().collect();
		assert_eq!(fields["code"], "a+b");
		assert_eq!(fields["redirect_uri"], redirect.as_str());
		assert_eq!(fields["client_id"], "test-app");
		assert_eq!(fields["client_secret"], "fixture");
		let digest = Sha256::digest(fields["code_verifier"].as_bytes());
		assert_eq!(URL_SAFE_NO_PAD.encode(digest), challenge);
	}

	#[test]
	fn reject_denied_or_ambiguous_callbacks_and_unexpected_scope() {
		for query in [
			"state=s&error=access_denied",
			"state=s&error=access_denied&code=x",
			"state=s&state=other&code=x",
			"state=s&code=x&code=y",
		] {
			assert_eq!(callback(&format!("GET /?{query} HTTP/1.1"), "s"), Err(AUTH));
		}
		let mut reply = json!({"scope":SCOPE,"access_token":"fixture"});
		assert_eq!(access_token(&reply).unwrap(), "fixture");
		reply["scope"] = json!(format!("{SCOPE} extra"));
		assert_eq!(access_token(&reply), Err(AUTH));
		reply["scope"] = json!(SCOPE);
		reply["access_token"] = json!("");
		assert_eq!(access_token(&reply), Err(AUTH));
	}

	#[test]
	fn validates_callback_and_resume_offsets() {
		assert_eq!(
			callback("GET /?state=one&code=a%2Bb HTTP/1.1", "one").unwrap(),
			"a+b"
		);
		assert!(callback("GET /?state=other&code=a HTTP/1.1", "one").is_err());
		assert_eq!(acknowledged(Some("bytes=0-255"), 512), Ok(256));
		assert!(acknowledged(Some("bytes=1-255"), 512).is_err());
		assert!(acknowledged(Some("bytes=0-512"), 512).is_err());
	}
}

#[cfg(test)]
mod synthetic {
	use std::sync::Arc;
	use std::sync::Mutex;

	use quant_core::MediaRef;

	use super::*;
	use crate::drive::Book;
	use crate::drive::CHANGED;
	use crate::drive::lock;

	#[derive(Default)]
	struct Remote {
		folder: Value,
		metadata: Value,
		content: Vec<u8>,
		complete: bool,
		uploads: usize,
		trash: usize,
		hide_completion: bool,
		denied: bool,
	}

	impl Remote {
		fn respond(&mut self, req: &reqwest::Request) -> Response {
			let body = req
				.body()
				.and_then(reqwest::Body::as_bytes)
				.unwrap_or_default();
			let mut reply = http::Response::builder();
			let data = match (req.method().as_str(), req.url().path()) {
				("GET", "/drive/v3/files/generateIds") => {
					json!({"ids":[if self.folder.is_null(){"dir"}else{"copy"}]})
				}
				("POST", "/drive/v3/files") => {
					self.folder = serde_json::from_slice(body).unwrap();
					self.folder["ownedByMe"] = json!(true);
					self.folder["shared"] = json!(false);
					self.folder["trashed"] = json!(false);
					self.folder["parents"] = json!(["root"]);
					self.folder.clone()
				}
				("GET", "/drive/v3/files/dir") => self.folder.clone(),
				("GET", "/drive/v3/files/copy") if self.denied => {
					reply = reply.status(401);
					Value::Null
				}
				("GET", "/drive/v3/files/copy") if !self.complete => {
					reply = reply.status(404);
					Value::Null
				}
				("GET", "/drive/v3/files/copy") => {
					if req.url().query() == Some("alt=media") {
						return reply.body(self.content.clone()).unwrap().into();
					}
					self.metadata.clone()
				}
				("POST", "/upload/drive/v3/files") => {
					self.uploads += 1;
					self.metadata = serde_json::from_slice(body).unwrap();
					assert_eq!(self.metadata["parents"], json!(["dir"]));
					assert!(!self.metadata.to_string().contains("selected-id"));
					reply = reply.header("Location", format!("{UPLOAD}?session=synthetic"));
					json!({})
				}
				("PUT", "/upload/drive/v3/files") => {
					if self.content.is_empty() {
						// Simulate losing the first acknowledgement after a
						// partial chunk.
						self.content.extend_from_slice(&body[..262_144]);
						reply = reply.status(503);
					} else if body.is_empty() {
						assert!(
							req.headers()["content-range"]
								.to_str()
								.unwrap()
								.starts_with("bytes */")
						);
						reply = reply.status(308).header("Range", "bytes=0-262143");
					} else {
						assert!(
							req.headers()["content-range"]
								.to_str()
								.unwrap()
								.starts_with("bytes 262144-")
						);
						self.content.extend_from_slice(body);
						self.complete = true;
						self.metadata["ownedByMe"] = json!(true);
						self.metadata["shared"] = json!(false);
						self.metadata["trashed"] = json!(false);
						self.metadata["size"] = json!(self.content.len().to_string());
						self.metadata["version"] = json!("1");
						self.metadata["sha256Checksum"] =
							json!(format!("{:x}", Sha256::digest(&self.content)));
						if self.hide_completion {
							reply = reply.status(403);
						}
					}
					self.metadata.clone()
				}
				("PATCH", "/drive/v3/files/copy") => {
					assert_eq!(
						serde_json::from_slice::<Value>(body).unwrap(),
						json!({"trashed":true})
					);
					self.trash += 1;
					json!({"id":"copy","trashed":true})
				}
				_ => panic!("unexpected operation"),
			};
			reply.body(data.to_string()).unwrap().into()
		}
	}

	fn fake(remote: &Arc<Mutex<Remote>>) -> Google {
		let state = Arc::clone(remote);
		Google {
			http: Client::new(),
			token: Zeroizing::new(String::new()),
			account: "test".into(),
			mock: Some(Box::new(move |req| state.lock().unwrap().respond(&req))),
		}
	}

	#[tokio::test]
	async fn selected_original_resumes_reconciles_and_expires_once() {
		let dir = tempfile::tempdir().unwrap();
		let path = dir.path().join("history");
		let _lock = lock(&path).unwrap();
		assert!(lock(&path).is_err());
		let remote = Arc::new(Mutex::new(Remote {
			hide_completion: true,
			..Remote::default()
		}));
		let mut g = fake(&remote);
		let mut book = Book::open(&path, &g).await.unwrap();
		assert!(!book.short);
		book.cleanup(&path, &g).await.unwrap();
		assert_eq!(remote.lock().unwrap().uploads, 0);
		let bytes = vec![41; CHUNK + 128];
		let media = MediaRef::of(&bytes, "audio/mp4");
		assert!(
			book.upload(&path, &g, "selected-id", &media, &bytes)
				.await
				.is_err()
		);
		assert_eq!(remote.lock().unwrap().content, bytes);
		g.account = "other".into();
		assert!(Book::open(&path, &g).await.is_err());
		g.account = "test".into();
		let mut book = Book::open(&path, &g).await.unwrap();
		book.cleanup(&path, &g).await.unwrap();
		assert!(
			book.upload(&path, &g, "selected-id", &media, &bytes)
				.await
				.is_err()
		);
		assert_eq!(remote.lock().unwrap().uploads, 1);
		let before = std::fs::read(&path).unwrap();
		assert!(book.recheck(&g, "other-id").await.is_err());
		book.recheck(&g, "selected-id").await.unwrap();
		assert_eq!(std::fs::read(&path).unwrap(), before);
		let f = book.files.get_mut("selected-id").unwrap();
		let when = f.verified.as_ref().unwrap().0;
		for (short, days) in [(true, 30), (false, 180)] {
			assert!(!f.due(short, when + days * 86_400 - 1));
			assert!(f.due(short, when + days * 86_400));
		}
		f.verified.as_mut().unwrap().0 -= 31 * 86_400;
		book.cleanup(&path, &g).await.unwrap();
		assert_eq!(remote.lock().unwrap().trash, 0);
		book.short = true;
		remote.lock().unwrap().folder["shared"] = json!(true);
		assert_eq!(book.cleanup(&path, &g).await, Err(CHANGED));
		remote.lock().unwrap().folder["shared"] = json!(false);
		let original = remote.lock().unwrap().metadata.clone();
		for (key, value) in [
			("shared", json!(true)),
			("ownedByMe", json!(false)),
			("parents", json!(["other"])),
			("appProperties", json!({})),
			("version", json!("2")),
			("sha256Checksum", json!("changed")),
			("name", json!("changed")),
			("id", json!("other")),
			("size", json!("0")),
		] {
			remote.lock().unwrap().metadata[key] = value;
			book.cleanup(&path, &g).await.unwrap();
			assert_eq!(remote.lock().unwrap().trash, 0);
			remote.lock().unwrap().metadata = original.clone();
		}
		book.cleanup(&path, &g).await.unwrap();
		let mut reopened = Book::open(&path, &g).await.unwrap();
		reopened.cleanup(&path, &g).await.unwrap();
		assert_eq!(remote.lock().unwrap().trash, 1);
	}

	#[tokio::test]
	async fn revoked_or_rate_limited_access_stops_before_upload() {
		for status in [401_u16, 403, 429] {
			let remote = Arc::new(Mutex::new(Remote::default()));
			let mut g = fake(&remote);
			g.mock = Some(Box::new(move |_| {
				http::Response::builder()
					.status(status)
					.body(String::new())
					.unwrap()
					.into()
			}));
			let error = g.allocate().await.unwrap_err();
			assert_ne!(error, FAILED);
			assert_eq!(error == AUTH, status == 401);
		}
	}

	/// 20 seconds of 8 kHz mono PCM. A valid WAV larger than the mock's
	/// interrupted first write, synthesized entirely in memory.
	fn tone() -> Vec<u8> {
		let mut wav = b"RIFF".to_vec();
		wav.extend(320_036_u32.to_le_bytes());
		wav.extend(b"WAVEfmt ");
		wav.extend(16_u32.to_le_bytes());
		wav.extend(1_u16.to_le_bytes());
		wav.extend(1_u16.to_le_bytes());
		wav.extend(8000_u32.to_le_bytes());
		wav.extend(16_000_u32.to_le_bytes());
		wav.extend(2_u16.to_le_bytes());
		wav.extend(16_u16.to_le_bytes());
		wav.extend(b"data");
		wav.extend(320_000_u32.to_le_bytes());
		for sample in 0..160_000 {
			let amplitude: i16 = if sample % 20 < 10 { 500 } else { -500 };
			wav.extend(amplitude.to_le_bytes());
		}
		wav
	}

	async fn serve_clip(listener: tokio::net::TcpListener, wav: Vec<u8>) {
		let media = MediaRef::of(&wav, "audio/wav");
		let hello = br#"{"service":"quant","version":"test","vault_id":"synthetic"}"#;
		let mut fetched = false;
		loop {
			let (mut socket, _) = listener.accept().await.unwrap();
			let mut buf = Vec::new();
			while !buf.ends_with(b"\r\n\r\n") {
				assert!(buf.len() < 8192);
				buf.push(socket.read_u8().await.unwrap());
			}
			let request = String::from_utf8(buf).unwrap();
			let (mime, body) = if request.starts_with("GET /v1/hello ") {
				("application/json", hello.as_slice())
			} else {
				assert!(request.starts_with(&format!("GET /v1/media/{} ", media.hash)));
				assert!(request.to_ascii_lowercase().contains("x-quant-signature:"));
				assert!(!fetched);
				fetched = true;
				("audio/wav", wav.as_slice())
			};
			let status = "HTTP/1.1 200 OK\r\nConnection: close\r\n";
			let length = body.len();
			let size = format!("Content-Length: {length}\r\n\r\n");
			let headers = format!("{status}Content-Type: {mime}\r\n{size}");
			socket.write_all(headers.as_bytes()).await.unwrap();
			socket.write_all(body).await.unwrap();
		}
	}

	#[tokio::test]
	async fn desktop_command_to_signed_original_and_verified_drive_snapshot() {
		use jiff::Timestamp;
		use quant_client::Endpoint;
		use quant_client::Identity;
		use quant_model::BackupStatus;
		use quant_model::Command;
		use quant_model::DriveAction;

		use crate::daemon::Job;
		use crate::daemon::Shared;
		use crate::drive::Controller;

		let dir = tempfile::tempdir().unwrap();
		let path = dir.path().join("test.json");
		let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
		let endpoint = Endpoint::Tcp(listener.local_addr().unwrap().to_string());
		let mut identity = Identity::generate("synthetic");
		identity.client = Some(quant_core::ClientId::new());
		let client = quant_client::Client::new(endpoint, identity);
		let wav = tone();
		let media = MediaRef::of(&wav, "audio/wav");
		let clips = [("selected-id".to_owned(), media)].into_iter().collect();
		let server = tokio::spawn(serve_clip(listener, wav.clone()));
		let shared = Arc::new(Shared::default());
		let remote = Arc::new(Mutex::new(Remote::default()));
		let mut controller = Controller {
			provider: Some(fake(&remote)),
			..Controller::default()
		};
		let expires = Timestamp::now() + jiff::SignedDuration::from_mins(2);
		let backup = DriveAction::Backup {
			id: "selected-id".into(),
		};
		let recheck = DriveAction::Recheck {
			id: "selected-id".into(),
		};
		let download = fake(&remote);
		for (action, fault) in [
			(DriveAction::Connect, None),
			(backup, None),
			(DriveAction::Check, None),
			(recheck.clone(), None),
			(recheck.clone(), Some("missing")),
			(recheck.clone(), Some("denied")),
			(recheck.clone(), Some("trashed")),
			(recheck.clone(), Some("changed")),
			(recheck, None),
		] {
			if matches!(action, DriveAction::Recheck { .. }) {
				let mut state = remote.lock().unwrap();
				state.complete = fault != Some("missing");
				state.denied = fault == Some("denied");
				state.metadata["trashed"] = json!(fault == Some("trashed"));
				let version = if fault == Some("changed") { "2" } else { "1" };
				state.metadata["version"] = json!(version);
			}
			let bytes = serde_json::to_vec(&Command::Drive(action.clone())).unwrap();
			let job = crate::service::job_for(serde_json::from_slice(&bytes).unwrap()).unwrap();
			let Job::Drive(request) = job else {
				panic!("wrong bridge job");
			};
			controller
				.request(request, client.clone(), &path, &clips, &shared, expires)
				.unwrap();
			let view = tokio::time::timeout(Duration::from_secs(15), async {
				loop {
					let view = shared.snapshot_since(0).unwrap().drive;
					if !view.busy {
						break view;
					}
					tokio::time::sleep(Duration::from_millis(10)).await;
				}
			})
			.await
			.unwrap();
			assert!(view.connected, "{}", view.message);
			if matches!(action, DriveAction::Backup { .. }) {
				// Only the test downloads audio. The real check uses metadata.
				let url = format!("{API}/files/copy?alt=media");
				let reply = download.send(download.http.get(url)).await.unwrap();
				let bytes = reply.bytes().await.unwrap();
				assert_eq!(Sha256::digest(&bytes), Sha256::digest(&wav));
			}
			let state = remote.lock().unwrap();
			if action == DriveAction::Connect {
				assert!(view.clips.is_empty());
				assert_eq!(state.uploads, 0);
			} else {
				let expected = if fault.is_some() {
					BackupStatus::Unconfirmed
				} else if matches!(action, DriveAction::Recheck { .. }) {
					BackupStatus::Confirmed
				} else {
					BackupStatus::Verified
				};
				assert_eq!(view.clips["selected-id"], expected);
				if fault == Some("missing") {
					assert!(view.message.contains("not found or inaccessible"));
				}
				if fault == Some("denied") {
					assert_eq!(view.message, AUTH);
				}
				assert_eq!(state.uploads, 1);
				assert_eq!(state.content, wav);
				assert_eq!(state.metadata["mimeType"], "audio/wav");
				assert_eq!(state.trash, 0);
			}
		}
		controller.stop(&shared).await;
		assert!(!shared.snapshot_since(0).unwrap().drive.connected);
		server.abort();
		assert!(server.await.unwrap_err().is_cancelled());
	}
}

//! One cancellable task per unlock. Only explicit Backup commands read media.
//! Persist remote IDs before upload so an uncertain result never creates a
//! second copy. A reconnect can verify it without reading the original.
mod google;
use std::collections::BTreeMap;
use std::collections::HashMap;
use std::fs::File;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use google::Google;
use google::nonce;
use jiff::Timestamp;
use quant_client::Client;
use quant_core::MediaRef;
use quant_model::BackupStatus;
use quant_model::DriveAction;
use quant_model::DriveView;
use serde::Deserialize;
use serde::Serialize;
use serde_json::Value;
use serde_json::json;
use sha2::Digest;
use sha2::Sha256;
use tokio::sync::mpsc;

use super::daemon::Shared;

type Result<T> = std::result::Result<T, &'static str>;
const STORAGE: &str =
	"Cannot save or open private Drive history. Check the whelmo client directory.";
const CHANGED: &str = "Private Drive folder or backup changed. Check Drive.";
const SOURCE: &str = "Cannot verify this original. Refresh Clips and check audio access.";
const FOLDER: &str = "application/vnd.google-apps.folder";

enum Work {
	Backup(String, MediaRef),
	Recheck(String),
	Check,
	Retention(bool),
}

#[derive(Default)]
pub(super) struct Controller {
	#[cfg(test)]
	provider: Option<Google>,
	active: Option<(mpsc::Sender<Work>, tokio::task::JoinHandle<()>)>,
}

impl Controller {
	pub async fn stop(&mut self, shared: &Shared) {
		if let Some((_, task)) = self.active.take() {
			task.abort();
			let _ = task.await;
			shared.update(|s| s.drive = DriveView::default());
		}
	}

	pub fn request(
		&mut self,
		action: DriveAction,
		client: Client,
		identity: &Path,
		media: &HashMap<String, MediaRef>,
		shared: &Arc<Shared>,
		expires: Timestamp,
	) -> std::result::Result<(), String> {
		let work = match action {
			DriveAction::Connect => {
				if self
					.active
					.as_ref()
					.is_some_and(|(_, task)| !task.is_finished())
				{
					return Err("Drive is already active".into());
				}
				let (tx, rx) = mpsc::channel(1);
				let shared = Arc::clone(shared);
				let path = identity.to_path_buf();
				shared.update(|s| {
					s.drive = DriveView {
						busy: true,
						message: "Finish connecting in your browser…".into(),
						..DriveView::default()
					}
				});
				let connect = Google::connect();
				#[cfg(test)]
				let connect = {
					let provider = self.provider.take();
					async move {
						match provider {
							Some(g) => Ok(g),
							None => connect.await,
						}
					}
				};
				let task = tokio::spawn(async move {
					let lifetime = Duration::from_secs_f64(
						expires
							.duration_since(Timestamp::now())
							.as_secs_f64()
							.clamp(0.0, 3300.0),
					);
					let run = session(client, &path, rx, &shared, connect);
					let result = tokio::time::timeout(lifetime, run).await;
					let message = result
						.unwrap_or(Err("Drive session ended. Reconnect to check backups."))
						.err()
						.unwrap_or_default();
					shared.update(|s| {
						s.drive = DriveView {
							message: message.into(),
							..DriveView::default()
						}
					});
				});
				self.active = Some((tx, task));
				return Ok(());
			}
			DriveAction::Backup { id } => {
				let source = media
					.get(&id)
					.filter(|m| m.size > 0 && m.mime.starts_with("audio/"))
					.ok_or(SOURCE)?;
				Work::Backup(id, source.clone())
			}
			DriveAction::Check => Work::Check,
			DriveAction::Recheck { id } => Work::Recheck(id),
			DriveAction::Retention { short } => Work::Retention(short),
			DriveAction::Disconnect => return Err("Already disconnected".into()),
		};
		let (tx, _) = self.active.as_ref().ok_or("Connect Drive first")?;
		let mut sent = false;
		shared.update(|s| {
			if s.drive.connected && !s.drive.busy && tx.try_send(work).is_ok() {
				s.drive.busy = true;
				s.drive.message = "Checking Drive…".into();
				sent = true;
			}
		});
		if !sent {
			return Err("Wait for Drive to finish or reconnect".into());
		}
		Ok(())
	}
}

async fn session(
	client: Client,
	identity: &Path,
	mut rx: mpsc::Receiver<Work>,
	shared: &Shared,
	connect: impl Future<Output = Result<Google>>,
) -> Result<()> {
	let vault = client.hello().await.map_err(|_| SOURCE)?.vault_id;
	let path =
		identity.with_file_name(format!("drive-{:x}.json", Sha256::digest(vault.as_bytes())));
	let g = connect.await?;
	let _lock = lock(&path)?;
	let mut book = Book::open(&path, &g).await?;
	let mut work = Work::Check;
	loop {
		if client.hello().await.map_err(|_| SOURCE)?.vault_id != vault {
			return Err(SOURCE);
		}
		let mut checked = None;
		let result = match work {
			Work::Recheck(id) => {
				let result = book.recheck(&g, &id).await;
				checked = Some((id, result.is_ok()));
				result
			}
			Work::Backup(id, media) => {
				shared.update(|s| s.drive.message = "Backing up one original…".into());
				let (_, bytes) = client.media(&media.hash, None).await.map_err(|_| SOURCE)?;
				if MediaRef::of(&bytes, &media.mime) != media {
					return Err(SOURCE);
				}
				book.upload(&path, &g, &id, &media, &bytes).await
			}
			Work::Retention(short) => {
				book.short = short;
				book.save(&path)?;
				book.cleanup(&path, &g).await
			}
			Work::Check => book.cleanup(&path, &g).await,
		};
		let message = result.unwrap_or_else(|error| error);
		let mut view = book.view(message);
		if let Some((id, matched)) = checked
			&& view.clips.get(&id) == Some(&BackupStatus::Verified)
		{
			let status = if matched {
				BackupStatus::Confirmed
			} else {
				BackupStatus::Unconfirmed
			};
			view.clips.insert(id, status);
		}
		shared.update(|s| s.drive = view);
		loop {
			tokio::select! {
				biased;
				next = rx.recv() => {
					let Some(next) = next else { return Ok(()) };
					work = next;
					break;
				}
				() = tokio::time::sleep(Duration::from_mins(15)) => {
					if book.files.values().any(|f| f.due(book.short, now())) {
						shared.update(|s| {
							s.drive.busy = true;
							s.drive.message = "Checking retention…".into();
						});
						work = Work::Check;
						break;
					}
				}
			}
		}
	}
}

fn now() -> i64 {
	Timestamp::now().as_second()
}

fn lock(path: &Path) -> Result<File> {
	let mut options = File::options();
	#[cfg(unix)]
	{
		use std::os::unix::fs::OpenOptionsExt;
		options.mode(0o600);
	}
	let file = options
		.write(true)
		.create(true)
		.truncate(false)
		.open(path.with_extension("lock"))
		.map_err(|_| STORAGE)?;
	file.try_lock()
		.map_err(|_| "Close the other whelmo Drive session first.")?;
	Ok(file)
}

#[derive(Serialize, Deserialize)]
struct Book {
	account: String,
	folder: String,
	parent: String,
	marker: String,
	short: bool,
	files: BTreeMap<String, CopyInfo>,
}

#[derive(Serialize, Deserialize, Clone)]
struct CopyInfo {
	id: String,
	tag: String,
	size: u64,
	mime: String,
	sha: String,
	verified: Option<(i64, String)>,
	trashed: bool,
}

impl CopyInfo {
	fn due(&self, short: bool, time: i64) -> bool {
		!self.trashed
			&& self.verified.as_ref().is_some_and(|(at, _)| {
				let days = if short { 30 } else { 180 };
				time.saturating_sub(*at) >= days * 86_400
			})
	}

	fn metadata(&self, book: &Book) -> Value {
		let extension = match self.mime.as_str() {
			"audio/mp4" => "m4a",
			"audio/wav" | "audio/x-wav" => "wav",
			"audio/mpeg" => "mp3",
			"audio/aac" => "aac",
			_ => "audio",
		};
		json!({
			"id": self.id,
			"name": format!("{}.{extension}",self.tag),
			"mimeType": self.mime,
			"parents": [book.folder],
			"appProperties": {"quantAudio": self.tag, "folder": book.marker}
		})
	}

	fn verify(&self, book: &Book, obj: &Value) -> Result<String> {
		private(obj, &self.metadata(book))?;
		let version = obj["version"]
			.as_str()
			.filter(|v| !v.is_empty())
			.ok_or(CHANGED)?;
		if obj["sha256Checksum"] != self.sha
			|| obj["size"].as_str().and_then(|s| s.parse::<u64>().ok()) != Some(self.size)
			|| self
				.verified
				.as_ref()
				.is_some_and(|(_, old)| old != version)
		{
			return Err(CHANGED);
		}
		Ok(version.into())
	}
}

fn private(obj: &Value, expected: &Value) -> Result<()> {
	if obj["ownedByMe"] != true
		|| obj["shared"] != false
		|| obj["trashed"] != false
		|| !expected
			.as_object()
			.ok_or(CHANGED)?
			.iter()
			.all(|(k, v)| obj[k] == *v)
	{
		return Err(CHANGED);
	}
	Ok(())
}

impl Book {
	fn save(&self, path: &Path) -> Result<()> {
		let mut tmp =
			tempfile::NamedTempFile::new_in(path.parent().ok_or(STORAGE)?).map_err(|_| STORAGE)?;
		serde_json::to_writer(&mut tmp, self).map_err(|_| STORAGE)?;
		tmp.as_file().sync_all().map_err(|_| STORAGE)?;
		tmp.persist(path).map_err(|_| STORAGE)?;
		#[cfg(unix)]
		File::open(path.parent().ok_or(STORAGE)?)
			.and_then(|dir| dir.sync_all())
			.map_err(|_| STORAGE)?;
		Ok(())
	}

	fn view(&self, message: &str) -> DriveView {
		let clips = self
			.files
			.iter()
			.map(|(id, f)| {
				let status = if f.trashed {
					BackupStatus::Trashed
				} else if f.verified.is_some() {
					BackupStatus::Verified
				} else {
					BackupStatus::Pending
				};
				(id.clone(), status)
			})
			.collect();
		DriveView {
			connected: true,
			busy: false,
			short: self.short,
			message: message.into(),
			clips,
		}
	}

	async fn open(path: &Path, g: &Google) -> Result<Self> {
		match File::open(path) {
			Ok(f) => {
				let book: Self = serde_json::from_reader(f).map_err(|_| STORAGE)?;
				book.check(g).await?;
				return Ok(book);
			}
			Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
			Err(_) => return Err(STORAGE),
		}
		let mut book = Self {
			account: g.account.clone(),
			folder: g.allocate().await?,
			marker: nonce()?,
			parent: String::new(),
			short: false,
			files: BTreeMap::new(),
		};
		g.folder(&book.folder_meta()).await?;
		let obj = g.get(&book.folder).await?.ok_or(CHANGED)?;
		book.parent = obj["parents"][0].as_str().ok_or(CHANGED)?.into();
		book.validate_folder(&obj)?;
		book.save(path)?;
		Ok(book)
	}

	fn folder_meta(&self) -> Value {
		json!({
			"id": self.folder,
			"name": "Quant Audio",
			"mimeType": FOLDER,
			"appProperties": {"quantFolder": self.marker}
		})
	}

	fn validate_folder(&self, obj: &Value) -> Result<()> {
		private(obj, &self.folder_meta())?;
		if obj["parents"] != json!([self.parent]) {
			return Err(CHANGED);
		}
		Ok(())
	}

	async fn check(&self, g: &Google) -> Result<()> {
		if self.account != g.account {
			return Err("Reconnect with the original Google account.");
		}
		self.validate_folder(&g.get(&self.folder).await?.ok_or(CHANGED)?)
	}

	// No history writes, media reads, retention changes or provider mutations.
	async fn recheck(&self, g: &Google, id: &str) -> Result<&'static str> {
		let file = self
			.files
			.get(id)
			.filter(|f| f.verified.is_some() && !f.trashed)
			.ok_or("No verified backup for this clip.")?;
		self.check(g).await?;
		let obj = g
			.get(&file.id)
			.await?
			.ok_or("Backup not found or inaccessible. Check Drive and account access.")?;
		file.verify(self, &obj)?;
		Ok("Drive metadata and checksum matched at this check.")
	}

	async fn upload(
		&mut self,
		path: &Path,
		g: &Google,
		id: &str,
		media: &MediaRef,
		bytes: &[u8],
	) -> Result<&'static str> {
		let sha = format!("{:x}", Sha256::digest(bytes));
		if !self.files.contains_key(id) {
			let info = CopyInfo {
				id: g.allocate().await?,
				tag: nonce()?,
				size: media.size,
				mime: media.mime.clone(),
				sha: sha.clone(),
				verified: None,
				trashed: false,
			};
			self.files.insert(id.to_owned(), info);
		}
		let file = &self.files[id];
		if file.sha != sha || file.mime != media.mime || file.verified.is_some() || file.trashed {
			return Err("Already backed up or changed.");
		}
		self.save(path)?;
		let obj = if let Some(obj) = g.get(&file.id).await? {
			obj
		} else {
			self.check(g).await?;
			g.upload(&file.metadata(self), bytes).await?;
			g.get(&file.id).await?.ok_or(CHANGED)?
		};
		let version = file.verify(self, &obj)?;
		self.files.get_mut(id).ok_or(STORAGE)?.verified = Some((now(), version));
		self.save(path)?;
		Ok("Original verified on Drive.")
	}

	async fn cleanup(&mut self, path: &Path, g: &Google) -> Result<&'static str> {
		let mut skipped = false;
		let candidates: Vec<_> = self
			.files
			.iter()
			.filter(|(_, f)| !f.trashed && (f.verified.is_none() || f.due(self.short, now())))
			.map(|(id, _)| id.clone())
			.collect();
		for key in candidates {
			let file = &self.files[&key];
			self.check(g).await?;
			let Some(obj) = g.get(&file.id).await? else {
				skipped = true;
				continue;
			};
			let Ok(version) = file.verify(self, &obj) else {
				skipped = true;
				continue;
			};
			if file.verified.is_none() {
				self.files.get_mut(&key).ok_or(STORAGE)?.verified = Some((now(), version));
			} else {
				g.trash(&file.id).await?;
				self.files.get_mut(&key).ok_or(STORAGE)?.trashed = true;
			}
			self.save(path)?;
		}
		Ok(if skipped {
			"Skipped missing or changed copies. Review Drive and retry pending clips."
		} else {
			"Retention checked."
		})
	}
}

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::fs::symlink;

use super::*;

fn setup(parent: &Path) -> PathBuf {
	let build = parent.join("web");
	fs::create_dir_all(build.join("pkg")).unwrap();
	fs::write(build.join("index.html"), b"index").unwrap();
	fs::write(build.join("pkg/quant_app.js"), b"script").unwrap();
	build
}

fn mode(path: &Path, bits: u32) {
	fs::set_permissions(path, fs::Permissions::from_mode(bits)).unwrap();
}

#[test]
fn reads_local_builds_through_trusted_aliases() {
	for fixture in [
		tempfile::tempdir().unwrap(),
		tempfile::tempdir_in("/tmp").unwrap(),
	] {
		let build = setup(fixture.path());
		mode(&build.join("index.html"), 0o444);
		let alias = fixture.path().join("current");
		symlink("web/pkg", &alias).unwrap();
		let configured = alias.join("..");
		let opened = Build::open(&configured).unwrap();
		assert_eq!(opened.read(Path::new("index.html")).unwrap(), b"index");
		assert_eq!(
			opened.read(Path::new("pkg/quant_app.js")).unwrap(),
			b"script"
		);
	}
}

#[test]
fn rejects_group_and_world_writes_in_builds() {
	let fixture = tempfile::tempdir().unwrap();
	let parent = fixture.path().join("parent");
	let build = setup(&parent);
	let pkg = build.join("pkg");
	let index = build.join("index.html");
	let script = pkg.join("quant_app.js");

	for (path, unsafe_mode, safe_mode) in [
		(&parent, 0o775, 0o755),
		(&build, 0o1777, 0o755),
		(&pkg, 0o775, 0o755),
		(&index, 0o666, 0o644),
		(&script, 0o664, 0o644),
	] {
		mode(path, unsafe_mode);
		let error = Build::open(&build)
			.and_then(|opened| {
				opened.read(Path::new("index.html"))?;
				opened.read(Path::new("pkg/quant_app.js"))
			})
			.unwrap_err();
		assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
		let message = error.to_string();
		let name = path.file_name().unwrap().to_string_lossy();
		assert!(message.contains("group- or world-writable"));
		assert!(message.contains(name.as_ref()));
		mode(path, safe_mode);
	}
}

#[test]
fn rejects_links_and_non_files_inside_the_build() {
	let fixture = tempfile::tempdir().unwrap();
	let build = setup(fixture.path());
	let opened = Build::open(&build).unwrap();
	let ordinary = fixture.path().join("other.html");
	fs::write(&ordinary, b"fixture").unwrap();
	let index = build.join("index.html");
	fs::remove_file(&index).unwrap();

	symlink(&ordinary, &index).unwrap();
	assert_eq!(
		opened.read(Path::new("index.html")).unwrap_err().kind(),
		io::ErrorKind::InvalidInput
	);
	fs::remove_file(&index).unwrap();

	fs::hard_link(&ordinary, &index).unwrap();
	assert_eq!(
		opened.read(Path::new("index.html")).unwrap_err().kind(),
		io::ErrorKind::InvalidInput
	);
	fs::remove_file(&index).unwrap();

	fs::create_dir(&index).unwrap();
	assert_eq!(
		opened.read(Path::new("index.html")).unwrap_err().kind(),
		io::ErrorKind::InvalidInput
	);

	fs::rename(build.join("pkg"), build.join("package")).unwrap();
	symlink("package", build.join("pkg")).unwrap();
	assert!(opened.read(Path::new("pkg/quant_app.js")).is_err());
}

#[test]
fn trusts_only_the_gateway_user_and_root() {
	let fd = rustix::fs::open("/", DIRECTORY, Mode::empty()).unwrap();
	let mut stat = rustix::fs::fstat(&fd).unwrap();
	let uid = geteuid().as_raw();
	assert_eq!(stat.st_uid, 0);
	assert!(check_owner(&stat).is_ok());
	stat.st_uid = uid;
	assert!(check_owner(&stat).is_ok());
	stat.st_uid = if uid == 1 { 2 } else { 1 };
	assert_eq!(
		check_owner(&stat).unwrap_err().kind(),
		io::ErrorKind::PermissionDenied
	);
}

#[cfg(target_os = "macos")]
#[test]
fn rejects_macos_acl_grants_with_safe_mode_bits() {
	let fixture = tempfile::tempdir().unwrap();
	let build = setup(fixture.path());
	let index = build.join("index.html");
	mode(&index, 0o644);

	for (entry, accepted) in [
		("group:everyone deny writeextattr", true),
		("group:everyone allow read", true),
		("group:everyone allow write", false),
	] {
		assert!(
			std::process::Command::new("/bin/chmod")
				.args(["+a", entry])
				.arg(&index)
				.status()
				.unwrap()
				.success()
		);

		let opened = Build::open(&build).unwrap();
		let result = opened.read(Path::new("index.html"));
		if accepted {
			assert_eq!(result.unwrap(), b"index");
		} else {
			let error = result.unwrap_err();
			assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
			assert!(error.to_string().contains("macOS ACL grants"));
		}
	}
}

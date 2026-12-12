//! Read the local JavaScript modules a generated web module imports.
//!
//! wasm-bindgen writes inline and local JavaScript into `pkg/snippets` and
//! makes the generated glue import each module. The same module strings are
//! in the wasm import section, so it is the exact, minification-proof list of
//! files the browser needs. Reading that section keeps the startup allowlist
//! closed: an unreferenced file next to a snippet is never named and never
//! served.

use std::io;
use std::path::PathBuf;

/// The module prefix wasm-bindgen gives generated snippet files.
const PREFIX: &str = "./snippets/";

/// The longest module path this gateway accepts.
const MAX_PATH: usize = 512;

/// One generated JavaScript module imported by the wasm module.
#[derive(Debug)]
pub(super) struct Import {
	/// The file path relative to the opened build, such as
	/// `pkg/snippets/leptoskit_web-0c938b5ee1188aa1/inline0.js`.
	pub(super) file: PathBuf,

	/// The URL the glue's relative import resolves to.
	pub(super) route: String,
}

/// The generated JavaScript modules named by `wasm`'s import section, in
/// first-seen order. Modules outside `./snippets/` are the glue's virtual
/// import object and are not files.
pub(super) fn required(wasm: &[u8]) -> io::Result<Vec<Import>> {
	let mut modules = Vec::new();

	for module in import_modules(wasm)? {
		let Some(relative) = module.strip_prefix(PREFIX) else {
			continue;
		};
		let import = checked(relative)?;

		if !modules.iter().any(|seen: &Import| seen.file == import.file) {
			modules.push(import);
		}
	}

	Ok(modules)
}

/// Turn the module-relative half of an import into a build path and URL.
/// Only plain relative JavaScript paths are supported; anything else is an
/// unsupported build rather than a file the gateway might look up.
fn checked(relative: &str) -> io::Result<Import> {
	let unsupported = |reason: &str| {
		io::Error::new(
			io::ErrorKind::InvalidInput,
			format!("unsupported generated snippet import `{PREFIX}{relative}`: {reason}"),
		)
	};

	if relative.is_empty() || relative.len() > MAX_PATH {
		return Err(unsupported("the path is empty or too long"));
	}

	if !std::path::Path::new(relative)
		.extension()
		.is_some_and(|extension| extension.eq_ignore_ascii_case("js"))
	{
		return Err(unsupported("the path does not name a JavaScript file"));
	}

	let mut file = PathBuf::from("pkg/snippets");

	for component in relative.split('/') {
		if component.is_empty() || component == "." || component == ".." {
			return Err(unsupported("the path has an empty or relative component"));
		}

		if !component
			.bytes()
			.all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
		{
			return Err(unsupported("the path has an unsupported character"));
		}

		file.push(component);
	}

	Ok(Import {
		file,
		route: format!("/pkg/snippets/{relative}"),
	})
}

/// Visit every import module name in a core WebAssembly module.
///
/// The section reader is deliberately small: wasm-bindgen modules import only
/// functions, so a function's import entry is a name pair, a kind byte and a
/// type index. Any other kind, or a malformed section, is reported instead of
/// guessed at.
fn import_modules(wasm: &[u8]) -> io::Result<Vec<&str>> {
	if wasm.len() < 8 || &wasm[..4] != b"\0asm" || wasm[4..8] != [1, 0, 0, 0] {
		return Err(invalid("the web module is not a WebAssembly 1.0 module"));
	}

	let mut sections = Reader::at(wasm, 8);
	let mut found: Option<Vec<&str>> = None;

	while sections.offset < sections.bytes.len() {
		let id = sections.byte()?;
		let size = sections.u32()? as usize;
		let start = sections.offset;
		let end = start
			.checked_add(size)
			.filter(|end| *end <= sections.bytes.len())
			.ok_or_else(|| invalid("a WebAssembly section extends past the module"))?;

		if id == 2 {
			if found.is_some() {
				return Err(invalid("the web module has more than one import section"));
			}

			found = Some(imports(&wasm[start..end])?);
		}

		sections.offset = end;
	}

	Ok(found.unwrap_or_default())
}

/// Read one import section's function module names.
fn imports(section: &[u8]) -> io::Result<Vec<&str>> {
	let mut imports = Reader::at(section, 0);
	let count = imports.u32()?;
	let mut modules = Vec::new();

	for _ in 0..count {
		let module = imports.name()?;
		let _field = imports.name()?;

		if imports.byte()? != 0 {
			return Err(invalid(
				"the web module imports something other than a function",
			));
		}

		imports.u32()?;
		modules.push(module);
	}

	if imports.offset != imports.bytes.len() {
		return Err(invalid("the web module's import section has trailing data"));
	}

	Ok(modules)
}

fn invalid(message: &str) -> io::Error {
	io::Error::new(io::ErrorKind::InvalidData, message.to_owned())
}

struct Reader<'a> {
	bytes: &'a [u8],
	offset: usize,
}

impl<'a> Reader<'a> {
	fn at(bytes: &'a [u8], offset: usize) -> Self {
		Self { bytes, offset }
	}

	fn byte(&mut self) -> io::Result<u8> {
		let byte = *self
			.bytes
			.get(self.offset)
			.ok_or_else(|| invalid("a WebAssembly value ends before its section"))?;
		self.offset += 1;
		Ok(byte)
	}

	fn u32(&mut self) -> io::Result<u32> {
		let mut value = 0u32;

		for shift in 0..5 {
			let byte = self.byte()?;
			let payload = u32::from(byte & 0x7f);

			if shift == 4 && payload > 0x0f {
				return Err(invalid("a WebAssembly integer does not fit in u32"));
			}

			value |= payload << (shift * 7);

			if byte & 0x80 == 0 {
				return Ok(value);
			}
		}

		Err(invalid("a WebAssembly integer does not fit in u32"))
	}

	fn name(&mut self) -> io::Result<&'a str> {
		let length = self.u32()? as usize;
		let end = self
			.offset
			.checked_add(length)
			.filter(|end| *end <= self.bytes.len())
			.ok_or_else(|| invalid("a WebAssembly name extends past its section"))?;
		let name = std::str::from_utf8(&self.bytes[self.offset..end])
			.map_err(|_| invalid("a WebAssembly name is not UTF-8"))?;
		self.offset = end;
		Ok(name)
	}
}

/// Build a module with only an import section, for tests that exercise the
/// gateway without a real client build.
#[cfg(test)]
pub(super) mod fixture {
	pub(crate) fn wasm(imports: &[&str]) -> Vec<u8> {
		wasm_with_kind(imports, 0)
	}

	pub(crate) fn wasm_with_kind(imports: &[&str], kind: u8) -> Vec<u8> {
		let mut section = Vec::new();
		leb(&mut section, u32::try_from(imports.len()).unwrap());

		for module in imports {
			name(&mut section, module);
			name(&mut section, "snippet");
			section.push(kind);
			leb(&mut section, 0);
		}

		let mut bytes = b"\0asm\x01\0\0\0".to_vec();
		bytes.push(2);
		leb(&mut bytes, u32::try_from(section.len()).unwrap());
		bytes.extend(section);
		bytes
	}

	fn leb(out: &mut Vec<u8>, mut value: u32) {
		loop {
			let byte = (value & 0x7f) as u8;
			value >>= 7;

			if value == 0 {
				out.push(byte);
				return;
			}

			out.push(byte | 0x80);
		}
	}

	fn name(out: &mut Vec<u8>, value: &str) {
		leb(out, u32::try_from(value.len()).unwrap());
		out.extend_from_slice(value.as_bytes());
	}
}

#[cfg(test)]
mod tests {
	use std::path::Path;

	use super::fixture::wasm;
	use super::fixture::wasm_with_kind;
	use super::*;

	#[test]
	fn returns_exactly_the_generated_modules_the_wasm_imports() {
		let wasm = wasm(&[
			"./quant_app_bg.js",
			"./snippets/leptoskit_web-0c938b5ee1188aa1/inline0.js",
			"./snippets/leptoskit_web-0c938b5ee1188aa1/inline0.js",
		]);
		let imports = required(&wasm).unwrap();

		assert_eq!(imports.len(), 1);
		assert_eq!(
			imports[0].file,
			Path::new("pkg/snippets/leptoskit_web-0c938b5ee1188aa1/inline0.js")
		);
		assert_eq!(
			imports[0].route,
			"/pkg/snippets/leptoskit_web-0c938b5ee1188aa1/inline0.js"
		);
	}

	#[test]
	fn follows_the_builds_names_instead_of_a_known_hash() {
		let imports = required(&wasm(&[
			"./snippets/another_app-0123456789abcdef/inline3.js",
			"./snippets/local/module.js",
		]))
		.unwrap();

		assert_eq!(
			imports
				.iter()
				.map(|import| import.file.clone())
				.collect::<Vec<_>>(),
			[
				PathBuf::from("pkg/snippets/another_app-0123456789abcdef/inline3.js"),
				PathBuf::from("pkg/snippets/local/module.js"),
			]
		);
	}

	#[test]
	fn a_build_without_snippets_has_no_imports() {
		assert!(required(b"\0asm\x01\0\0\0").unwrap().is_empty());
		assert!(required(&wasm(&["./quant_app_bg.js"])).unwrap().is_empty());
	}

	#[test]
	fn refuses_paths_the_browser_could_escape_with() {
		for module in [
			"./snippets/../quant.db",
			"./snippets/a/../../quant.db",
			"./snippets//inline0.js",
			"./snippets/./inline0.js",
			"./snippets/a/inline0",
			"./snippets/a/inline0.js?cache=1",
			"./snippets/a/%2e%2e/quant.db.js",
			"./snippets/a/inline 0.js",
		] {
			let error = required(&wasm(&[module])).unwrap_err();
			assert_eq!(error.kind(), io::ErrorKind::InvalidInput, "{module}");
		}
	}

	#[test]
	fn refuses_modules_that_are_not_webassembly() {
		for wasm in [b"\0asm".as_slice(), b"not wasm", b"\0asm\x02\0\0\0"] {
			let error = required(wasm).unwrap_err();
			assert_eq!(error.kind(), io::ErrorKind::InvalidData);
		}
	}

	#[test]
	fn refuses_truncated_and_unsupported_import_sections() {
		let good = wasm(&["./snippets/a/inline0.js"]);

		for length in 9..good.len() {
			assert!(required(&good[..length]).is_err(), "{length}");
		}

		assert_eq!(
			required(&wasm_with_kind(&["./snippets/a/inline0.js"], 1))
				.unwrap_err()
				.kind(),
			io::ErrorKind::InvalidData
		);
	}
}

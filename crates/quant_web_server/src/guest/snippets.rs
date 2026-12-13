//! Read the local JavaScript modules a generated web module imports.
//!
//! wasm-bindgen writes inline and local JavaScript into `pkg/snippets` and
//! makes the generated glue import each module. The same module strings are
//! in the wasm import section, so it is the exact, minification-proof list of
//! files the browser needs. Reading that section keeps the startup allowlist
//! closed: an unreferenced file next to a snippet is never named and never
//! served. `wasmparser` reads the section; the gateway owns only the exact
//! file path and URL policy for the names it finds.

use std::io;
use std::path::PathBuf;

use wasmparser::Encoding;
use wasmparser::Parser;
use wasmparser::Payload;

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

/// The module name of every import in a core WebAssembly module, in order.
///
/// Import kind does not matter: only the module name becomes a file path, so
/// a memory, table, global or tag import is read the same way as a function.
/// `wasmparser` bounds-checks every section and rejects a damaged module,
/// including a repeated import section or bytes that cannot start a section,
/// so a corrupt build stops startup instead of serving a short list.
fn import_modules(wasm: &[u8]) -> io::Result<Vec<&str>> {
	let mut payloads = Parser::new(0).parse_all(wasm);

	let header = payloads
		.next()
		.transpose()
		.map_err(|error| malformed(&error))?
		.ok_or_else(|| invalid("the web module is empty"))?;

	if !matches!(
		header,
		Payload::Version {
			encoding: Encoding::Module,
			..
		}
	) {
		return Err(invalid("the web module is not a core WebAssembly module"));
	}

	let mut modules = Vec::new();

	for payload in payloads {
		let Payload::ImportSection(section) = payload.map_err(|error| malformed(&error))? else {
			continue;
		};

		for import in section.into_imports() {
			modules.push(import.map_err(|error| malformed(&error))?.module);
		}
	}

	Ok(modules)
}

fn invalid(message: &str) -> io::Error {
	io::Error::new(io::ErrorKind::InvalidData, message.to_owned())
}

fn malformed(error: &wasmparser::BinaryReaderError) -> io::Error {
	invalid(&format!("the web module is malformed: {error}"))
}

/// Build a module for tests that exercise the gateway without a real client
/// build.
#[cfg(test)]
pub(super) mod fixture {
	use wasm_encoder::EntityType;
	use wasm_encoder::ImportSection;
	use wasm_encoder::MemoryType;
	use wasm_encoder::Module;
	use wasm_encoder::TypeSection;

	/// A module that imports each name as a function, like the glue does.
	pub(crate) fn wasm(modules: &[&str]) -> Vec<u8> {
		let mut types = TypeSection::new();
		types.ty().function([], []);

		let mut imports = ImportSection::new();
		for module in modules {
			imports.import(module, "snippet", EntityType::Function(0));
		}

		let mut bytes = Module::new();
		bytes.section(&types);
		bytes.section(&imports);
		bytes.finish()
	}

	/// A module whose imports are memories. A memory import needs no type
	/// section, so the import section is the only section after the header.
	pub(crate) fn memory_imports(modules: &[&str]) -> Vec<u8> {
		let mut imports = ImportSection::new();
		for module in modules {
			imports.import(
				module,
				"snippet",
				EntityType::Memory(MemoryType {
					minimum: 1,
					maximum: None,
					memory64: false,
					shared: false,
					page_size_log2: None,
				}),
			);
		}

		let mut bytes = Module::new();
		bytes.section(&imports);
		bytes.finish()
	}

	/// A module that repeats its import section, which the format forbids.
	pub(crate) fn repeated_import_sections(module: &str) -> Vec<u8> {
		let mut imports = ImportSection::new();
		imports.import(module, "snippet", EntityType::Function(0));

		let mut bytes = Module::new();
		bytes.section(&imports);
		bytes.section(&imports);
		bytes.finish()
	}
}

#[cfg(test)]
mod tests {
	use std::path::Path;

	use super::fixture::memory_imports;
	use super::fixture::repeated_import_sections;
	use super::fixture::wasm;
	use super::*;

	#[test]
	fn returns_exactly_the_generated_modules_the_wasm_imports() {
		let imports = required(&wasm(&[
			"./quant_app_bg.js",
			"./snippets/leptoskit_web-0c938b5ee1188aa1/inline0.js",
			"./snippets/leptoskit_web-0c938b5ee1188aa1/inline0.js",
		]))
		.unwrap();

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
	fn reads_non_function_imports_for_their_module_name() {
		let imports = required(&memory_imports(&[
			"./snippets/local/module.js",
			"./snippets/another/module.js",
		]))
		.unwrap();

		assert_eq!(
			imports
				.iter()
				.map(|import| &import.route)
				.collect::<Vec<_>>(),
			[
				"/pkg/snippets/local/module.js",
				"/pkg/snippets/another/module.js",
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
		for wasm in [
			b"".as_slice(),
			b"\0asm",
			b"not wasm",
			b"\0asm\x02\0\0\0",
			b"\0asm\x0d\0\x01\0",
		] {
			let error = required(wasm).unwrap_err();
			assert_eq!(error.kind(), io::ErrorKind::InvalidData, "{wasm:?}");
		}
	}

	#[test]
	fn refuses_truncated_modules() {
		let good = memory_imports(&["./snippets/a/inline0.js"]);

		for length in 9..good.len() {
			assert!(required(&good[..length]).is_err(), "{length}");
		}
	}

	#[test]
	fn refuses_a_repeated_import_section() {
		let error = required(&repeated_import_sections("./snippets/a/inline0.js")).unwrap_err();
		assert_eq!(error.kind(), io::ErrorKind::InvalidData);
	}

	#[test]
	fn refuses_bytes_after_the_module() {
		let mut bytes = wasm(&["./snippets/a/inline0.js"]);
		bytes.extend_from_slice(&[0xff, 0xff]);

		let error = required(&bytes).unwrap_err();
		assert_eq!(error.kind(), io::ErrorKind::InvalidData);
	}
}

//! Declare the app's build platforms for Leptoskit and minify the inlined
//! landing stylesheet at compile time.

use std::fs;
use std::path::Path;
use std::path::PathBuf;

fn main() -> Result<(), Box<dyn std::error::Error>> {
	leptoskit_build::platforms()?;

	if std::env::var_os("CARGO_FEATURE_SSR").is_some() {
		let css_path = Path::new("../../assets/landing/app.css");
		println!("cargo:rerun-if-changed={}", css_path.display());
		let raw = fs::read_to_string(css_path)?;
		let minified = minify_css(&raw);
		let out_dir = PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR is set"));
		fs::write(out_dir.join("app.min.css"), minified)?;
	}
	Ok(())
}

/// Conservative, spec-safe CSS minifier: removes `/* ... */` comments,
/// collapses runs of whitespace outside string literals, strips optional
/// whitespace around delimiters without altering descendant combinators or
/// `calc()` / `color-mix()` expressions, and omits trailing semicolons before
/// `}`.
fn minify_css(input: &str) -> String {
	let bytes = input.as_bytes();
	let mut out = Vec::with_capacity(bytes.len());
	let mut i = 0;
	let mut pending_space = false;
	let mut in_string: Option<u8> = None;

	while i < bytes.len() {
		let b = bytes[i];
		if let Some(quote) = in_string {
			out.push(b);
			if b == b'\\' && i + 1 < bytes.len() {
				i += 1;
				out.push(bytes[i]);
			} else if b == quote {
				in_string = None;
			}
			i += 1;
			continue;
		}
		if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'*' {
			i += 2;
			while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
				i += 1;
			}
			i = (i + 2).min(bytes.len());
			pending_space = !out.is_empty();
			continue;
		}
		if b.is_ascii_whitespace() {
			pending_space = !out.is_empty();
			i += 1;
			continue;
		}
		if b == b'"' || b == b'\'' {
			if pending_space {
				push_space_if_needed(&mut out, b);
				pending_space = false;
			}
			in_string = Some(b);
			out.push(b);
			i += 1;
			continue;
		}
		if b == b'}' && out.last() == Some(&b';') {
			out.pop();
		}
		if pending_space {
			push_space_if_needed(&mut out, b);
			pending_space = false;
		}
		out.push(b);
		i += 1;
	}
	String::from_utf8(out).expect("CSS input is valid UTF-8 and minification preserves UTF-8")
}

fn push_space_if_needed(out: &mut Vec<u8>, next: u8) {
	let Some(prev) = out.last().copied() else {
		return;
	};
	// Never strip space before `:` (descendant before pseudo-class like
	// `#site :where(...)`) or before `(` (media queries like `and (...)`).
	let drop_after_prev = matches!(prev, b'{' | b'}' | b';' | b',' | b':' | b'(' | b'>');
	let drop_before_next = matches!(next, b'{' | b'}' | b';' | b',' | b')' | b'>');
	if !(drop_after_prev || drop_before_next) {
		out.push(b' ');
	}
}

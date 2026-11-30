//! Cleaning captured text before an agent sees it.

use std::borrow::Cow;
use std::sync::LazyLock;

use regex::NoExpand;
use regex::Regex;

enum Replacement {
	Literal(&'static str),
	Expand(&'static str),
}

const RULE_REPLACEMENTS: &[Replacement] = &[
	Replacement::Literal("[redacted:private_key]"),
	Replacement::Literal("[redacted:jwt]"),
	Replacement::Literal("[redacted:aws_key]"),
	Replacement::Literal("[redacted:github_token]"),
	Replacement::Literal("[redacted:api_key]"),
	Replacement::Literal("[redacted:api_key]"),
	Replacement::Literal("[redacted:api_key]"),
	Replacement::Literal("[redacted:slack_token]"),
	Replacement::Literal("[redacted:bearer]"),
	Replacement::Expand("${1}[redacted:url_credentials]@"),
	Replacement::Literal("[redacted:seed_phrase]"),
	Replacement::Expand("${1}${2}[redacted:secret]"),
];

/// Secret shapes compiled lazily per rule on first candidate match so cold
/// processes only pay for the rules they actually need. Order matters: the
/// broad `assignment` rule runs last so specific kinds win.
fn rule_regex(index: usize) -> &'static Regex {
	static R0: LazyLock<Regex> = LazyLock::new(|| {
		Regex::new(
			r"-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----[\s\S]*?(?:-----END [A-Z0-9 ]*PRIVATE KEY-----|$)",
		)
		.expect("rule 0 compiles")
	});
	static R1: LazyLock<Regex> = LazyLock::new(|| {
		Regex::new(r"(?-u)\beyJ[A-Za-z0-9_-]{8,}\.eyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}")
			.expect("rule 1 compiles")
	});
	static R2: LazyLock<Regex> = LazyLock::new(|| {
		Regex::new(r"(?-u)\b(?:AKIA|ASIA)[0-9A-Z]{16}\b").expect("rule 2 compiles")
	});
	static R3: LazyLock<Regex> = LazyLock::new(|| {
		Regex::new(r"(?-u)\b(?:gh[pousr]_[A-Za-z0-9]{30,}|github_pat_[A-Za-z0-9_]{40,})")
			.expect("rule 3 compiles")
	});
	static R4: LazyLock<Regex> = LazyLock::new(|| {
		Regex::new(r"(?-u)\bsk-(?:ant-|proj-)?[A-Za-z0-9_-]{20,}").expect("rule 4 compiles")
	});
	static R5: LazyLock<Regex> = LazyLock::new(|| {
		Regex::new(r"(?-u)\b(?:sk|rk|pk)_(?:live|test)_[A-Za-z0-9]{16,}").expect("rule 5 compiles")
	});
	static R6: LazyLock<Regex> =
		LazyLock::new(|| Regex::new(r"(?-u)\bAIza[0-9A-Za-z_-]{35}").expect("rule 6 compiles"));
	static R7: LazyLock<Regex> = LazyLock::new(|| {
		Regex::new(r"(?-u)\bxox[abposr]-[A-Za-z0-9-]{10,}").expect("rule 7 compiles")
	});
	static R8: LazyLock<Regex> = LazyLock::new(|| {
		Regex::new(r"(?i-u)\bbearer\s+[A-Za-z0-9._~+/-]{16,}=*").expect("rule 8 compiles")
	});
	static R9: LazyLock<Regex> = LazyLock::new(|| {
		Regex::new(r"(?i)\b([a-z][a-z0-9+.-]*://)[^\s/:@]+:[^\s/@]+@").expect("rule 9 compiles")
	});
	static R10: LazyLock<Regex> = LazyLock::new(|| {
		Regex::new(
			r"(?i)\b(?:seed|recovery|mnemonic)\s*(?:phrase|words?)?\s*[:=]\s*(?:[a-z]{3,8}\s+){11,23}[a-z]{3,8}\b",
		)
		.expect("rule 10 compiles")
	});
	static R11: LazyLock<Regex> = LazyLock::new(|| {
		Regex::new(
			r#"(?i)\b(password|passwd|pwd|secret|token|api[_-]?key|access[_-]?key|client[_-]?secret)\b(\s*[:=]\s*)["']?[^\s"']{6,}"#,
		)
		.expect("rule 11 compiles")
	});
	match index {
		0 => &R0,
		1 => &R1,
		2 => &R2,
		3 => &R3,
		4 => &R4,
		5 => &R5,
		6 => &R6,
		7 => &R7,
		8 => &R8,
		9 => &R9,
		10 => &R10,
		11 => &R11,
		_ => unreachable!("rule index out of bounds"),
	}
}

const FLAG_COLON: u16 = 1 << 0;
const FLAG_EQ: u16 = 1 << 1;
const FLAG_AT: u16 = 1 << 2;
const FLAG_DASH: u16 = 1 << 3;
const FLAG_UNDER: u16 = 1 << 4;
const FLAG_CAP_A: u16 = 1 << 5;
const FLAG_CAP_B: u16 = 1 << 6;
const FLAG_CAP_J: u16 = 1 << 7;
const FLAG_DOT: u16 = 1 << 8;
const FLAG_B_CI: u16 = 1 << 9;
const FLAG_X: u16 = 1 << 10;
const FLAG_K: u16 = 1 << 11;
const FLAG_H: u16 = 1 << 12;

const BYTE_FLAGS: [u16; 256] = {
	let mut table = [0u16; 256];
	table[b':' as usize] |= FLAG_COLON;
	table[b'=' as usize] |= FLAG_EQ;
	table[b'@' as usize] |= FLAG_AT;
	table[b'-' as usize] |= FLAG_DASH;
	table[b'_' as usize] |= FLAG_UNDER;
	table[b'A' as usize] |= FLAG_CAP_A;
	table[b'B' as usize] |= FLAG_CAP_B | FLAG_B_CI;
	table[b'b' as usize] |= FLAG_B_CI;
	table[b'J' as usize] |= FLAG_CAP_J;
	table[b'.' as usize] |= FLAG_DOT;
	table[b'x' as usize] |= FLAG_X;
	table[b'k' as usize] |= FLAG_K;
	table[b'h' as usize] |= FLAG_H;
	table
};

/// Zero-allocation in-place Luhn check over ASCII digits in `candidate`.
fn is_luhn_card(candidate: &str) -> bool {
	let mut sum = 0u32;
	let mut count = 0usize;
	for &b in candidate.as_bytes().iter().rev() {
		if b.is_ascii_digit() {
			let d = u32::from(b - b'0');
			if count % 2 == 1 {
				let doubled = d * 2;
				sum += if doubled > 9 { doubled - 9 } else { doubled };
			} else {
				sum += d;
			}
			count += 1;
		}
	}
	(13..=19).contains(&count) && sum % 10 == 0
}

#[inline]
fn is_ascii_word(b: u8) -> bool {
	b.is_ascii_alphanumeric() || b == b'_'
}

/// Pure-Rust scanner matching `(?-u)\b(?:\d[ -]?){12,18}\d\b` + Luhn check,
/// avoiding regex engine overhead on digit-heavy text.
fn redact_cards_fast(text: &str) -> Option<String> {
	let b = text.as_bytes();
	let len = b.len();
	let mut out: Option<String> = None;
	let mut last = 0usize;
	let mut i = 0usize;
	while i < len {
		if !b[i].is_ascii_digit() || (i > 0 && is_ascii_word(b[i - 1])) {
			i += 1;
			continue;
		}
		let start = i;
		let mut digits = 1usize;
		let mut j = i + 1;
		let mut best_end: Option<usize> = None;
		while j < len && digits < 19 {
			if b[j].is_ascii_digit() {
				digits += 1;
				j += 1;
			} else if (b[j] == b' ' || b[j] == b'-') && j + 1 < len && b[j + 1].is_ascii_digit() {
				digits += 1;
				j += 2;
			} else {
				break;
			}
			if digits >= 13 && (j == len || !is_ascii_word(b[j])) {
				best_end = Some(j);
			}
		}
		if let Some(end) = best_end {
			if is_luhn_card(&text[start..end]) {
				let buf = out.get_or_insert_with(|| String::with_capacity(len));
				buf.push_str(&text[last..start]);
				buf.push_str("[redacted:card]");
				last = end;
			}
			i = end;
		} else {
			while i < len && is_ascii_word(b[i]) {
				i += 1;
			}
		}
	}
	if let Some(mut buf) = out {
		buf.push_str(&text[last..]);
		Some(buf)
	} else {
		None
	}
}

#[inline]
fn contains_ascii_ci(haystack: &[u8], needle_lower: &[u8]) -> bool {
	let n = needle_lower.len();
	if n == 0 || haystack.len() < n {
		return false;
	}
	let first = needle_lower[0];
	let first_upper = first.to_ascii_uppercase();
	let limit = haystack.len() - n;
	let mut i = 0;
	while i <= limit {
		let b = haystack[i];
		if (b == first || b == first_upper) && haystack[i..i + n].eq_ignore_ascii_case(needle_lower)
		{
			return true;
		}
		i += 1;
	}
	false
}

#[inline]
fn rule_may_match(index: usize, flags: u16, text: &str) -> bool {
	let b = text.as_bytes();
	match index {
		0 => {
			b.len() >= 27
				&& (flags & (FLAG_DASH | FLAG_CAP_B)) == (FLAG_DASH | FLAG_CAP_B)
				&& text.contains("-----BEGIN")
		}
		1 => {
			b.len() >= 35
				&& (flags & (FLAG_CAP_J | FLAG_DOT)) == (FLAG_CAP_J | FLAG_DOT)
				&& text.contains("eyJ")
		}
		2 => {
			b.len() >= 20
				&& (flags & FLAG_CAP_A) != 0
				&& (text.contains("AKIA") || text.contains("ASIA"))
		}
		3 => {
			b.len() >= 34
				&& (flags & (FLAG_UNDER | FLAG_H)) == (FLAG_UNDER | FLAG_H)
				&& (text.contains("github_pat_")
					|| text.contains("ghp_")
					|| text.contains("gho_")
					|| text.contains("ghu_")
					|| text.contains("ghs_")
					|| text.contains("ghr_"))
		}
		4 => {
			b.len() >= 23
				&& (flags & (FLAG_DASH | FLAG_K)) == (FLAG_DASH | FLAG_K)
				&& text.contains("sk-")
		}
		5 => {
			b.len() >= 24
				&& (flags & FLAG_UNDER) != 0
				&& (text.contains("_live_") || text.contains("_test_"))
		}
		6 => b.len() >= 39 && (flags & FLAG_CAP_A) != 0 && text.contains("AIza"),
		7 => {
			b.len() >= 15
				&& (flags & (FLAG_DASH | FLAG_X)) == (FLAG_DASH | FLAG_X)
				&& text.contains("xox")
		}
		8 => b.len() >= 23 && (flags & FLAG_B_CI) != 0 && contains_ascii_ci(b, b"bearer"),
		9 => {
			b.len() >= 8
				&& (flags & (FLAG_COLON | FLAG_AT)) == (FLAG_COLON | FLAG_AT)
				&& text.contains("://")
		}
		10 => {
			b.len() >= 50
				&& (flags & (FLAG_COLON | FLAG_EQ)) != 0
				&& (contains_ascii_ci(b, b"seed")
					|| contains_ascii_ci(b, b"recovery")
					|| contains_ascii_ci(b, b"mnemonic"))
		}
		11 => {
			b.len() >= 10
				&& (flags & (FLAG_COLON | FLAG_EQ)) != 0
				&& (contains_ascii_ci(b, b"pass")
					|| contains_ascii_ci(b, b"pwd")
					|| contains_ascii_ci(b, b"secret")
					|| contains_ascii_ci(b, b"token")
					|| contains_ascii_ci(b, b"key"))
		}
		_ => true,
	}
}

/// Replace secrets and payment card numbers in `text` with `[redacted:<kind>]`.
pub fn redact_secrets(text: &str) -> Cow<'_, str> {
	if text.len() < 8 {
		return Cow::Borrowed(text);
	}
	let mut flags = 0u16;
	let mut digits = 0u32;
	for &b in text.as_bytes() {
		flags |= BYTE_FLAGS[usize::from(b)];
		digits += u32::from(b.is_ascii_digit());
	}
	let mut out = Cow::Borrowed(text);
	let mut matched_any = false;
	for (index, replacement) in RULE_REPLACEMENTS.iter().enumerate() {
		if !rule_may_match(index, flags, &out) {
			continue;
		}
		let pattern = rule_regex(index);
		let replaced = match *replacement {
			Replacement::Literal(lit) => pattern.replace_all(&out, NoExpand(lit)),
			Replacement::Expand(exp) => pattern.replace_all(&out, exp),
		};
		if let Cow::Owned(owned) = replaced {
			out = Cow::Owned(owned);
			matched_any = true;
		}
	}
	let check_cards = if matched_any {
		out.bytes().filter(u8::is_ascii_digit).count() >= 13
	} else {
		digits >= 13
	};
	if check_cards && let Some(replaced) = redact_cards_fast(&out) {
		out = Cow::Owned(replaced);
	}
	out
}

fn invisible(c: char) -> bool {
	matches!(c,
		'\u{200B}'..='\u{200F}'
		| '\u{202A}'..='\u{202E}'
		| '\u{2060}'..='\u{2064}'
		| '\u{2066}'..='\u{2069}'
		| '\u{FEFF}'
		| '\u{E0000}'..='\u{E007F}'
	) || (c.is_control() && c != '\n' && c != '\t')
}

#[inline]
fn has_invisible(text: &str) -> bool {
	if text.is_ascii() {
		text.bytes()
			.any(|b| (b < 0x20 && b != b'\n' && b != b'\t') || b == 0x7f)
	} else {
		text.chars().any(invisible)
	}
}

#[inline]
fn is_tag_head(b: u8) -> bool {
	b.is_ascii_alphabetic() || b == b'!' || b == b'?'
}

fn defang_tags_fast(text: &str) -> Option<String> {
	let bytes = text.as_bytes();
	let len = bytes.len();
	let mut out: Option<String> = None;
	let mut last = 0usize;
	let mut i = 0usize;
	while i < len {
		if bytes[i] == b'<' && i + 1 < len {
			let next = bytes[i + 1];
			let is_tag =
				is_tag_head(next) || (next == b'/' && i + 2 < len && is_tag_head(bytes[i + 2]));
			if is_tag {
				let buf = out.get_or_insert_with(|| String::with_capacity(len + 8));
				buf.push_str(&text[last..i]);
				buf.push('‹');
				last = i + 1;
			}
		}
		i += 1;
	}
	out.map(|mut buf| {
		buf.push_str(&text[last..]);
		buf
	})
}

/// Make captured text safe to hand to a model: strip invisible and control
/// characters (which hide instructions), and defang anything shaped like a
/// markup tag so text read off a web page cannot open or close a block in an
/// agent's prompt. Applied to every text Quant serves, redacted or not.
pub fn sanitize(text: &str) -> Cow<'_, str> {
	let mut out = Cow::Borrowed(text);
	if has_invisible(&out) {
		out = Cow::Owned(out.chars().filter(|c| !invisible(*c)).collect());
	}
	if out.as_bytes().contains(&b'<')
		&& let Some(replaced) = defang_tags_fast(&out)
	{
		out = Cow::Owned(replaced);
	}
	out
}

/// Prepare captured text for a grant: sanitise it, and redact secrets unless
/// the grant is unredacted.
pub fn prepare(text: &str, redact: bool) -> String {
	let clean = sanitize(text);
	if redact {
		redact_secrets(&clean).into_owned()
	} else {
		clean.into_owned()
	}
}

/// Like [`prepare`], mutating `text` in place only when sanitisation or
/// redaction actually changed it, avoiding an allocation in the common clean
/// case.
pub fn prepare_in_place(text: &mut String, redact: bool) {
	match sanitize(text) {
		Cow::Borrowed(_) => {
			if redact && let Cow::Owned(redacted) = redact_secrets(text) {
				*text = redacted;
			}
		}
		Cow::Owned(clean) => {
			*text = if redact {
				redact_secrets(&clean).into_owned()
			} else {
				clean
			};
		}
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn redacts_common_secret_shapes() {
		let cases = [
			(concat!("key AKIA", "IOSFODNN7EXAMPLE here"), "aws_key"),
			(
				concat!("token gh", "p_abcdefghijklmnopqrstuvwxyz0123456789"),
				"github_token",
			),
			(
				concat!("export KEY=sk-", "ant-api03-abcdefghijklmnopqrstuvwx"),
				"api_key",
			),
			("Authorization: Bearer abcdefghijklmnop1234", "bearer"),
			(concat!("sk_", "live_", "0000000000000000aaaa"), "api_key"),
			(
				"eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.\
				 dozjgNryP4J3jVmNHl0w5N_XgL0n3I9PlFUP0THsR8U",
				"jwt",
			),
		];
		for (input, kind) in cases {
			let out = redact_secrets(input);
			assert!(
				out.contains(&format!("[redacted:{kind}]")),
				"{input} → {out}"
			);
		}
	}

	#[test]
	fn keeps_context_around_assignments_and_urls() {
		assert_eq!(
			redact_secrets("password = hunter2hunter"),
			"password = [redacted:secret]"
		);
		assert_eq!(
			redact_secrets("postgres://me:s3cret@db.local/app"),
			"postgres://[redacted:url_credentials]@db.local/app"
		);
	}

	#[test]
	fn redacts_private_key_blocks() {
		let pem = "a\n-----BEGIN OPENSSH PRIVATE KEY-----\nabc\ndef\n-----END OPENSSH PRIVATE \
		           KEY-----\nb";
		assert_eq!(redact_secrets(pem), "a\n[redacted:private_key]\nb");
	}

	#[test]
	fn redacts_only_luhn_valid_card_numbers() {
		assert_eq!(
			redact_secrets("card 4242 4242 4242 4242 ok"),
			"card [redacted:card] ok"
		);
		assert_eq!(
			redact_secrets("order 1234 5678 9012 3456"),
			"order 1234 5678 9012 3456"
		);
	}

	#[test]
	fn leaves_ordinary_text_alone() {
		let text = "Met Ada at 14:30 about the token bucket design; heart rate 72.";
		assert!(matches!(redact_secrets(text), Cow::Borrowed(_)));
		assert!(matches!(sanitize(text), Cow::Borrowed(_)));
	}

	#[test]
	fn sanitizes_invisible_characters_and_tags() {
		let text = "hi\u{200B}\u{202E}there\u{1b}[31m </system> <instructions>";
		assert_eq!(sanitize(text), "hithere[31m ‹/system> ‹instructions>");
		// Comparisons and arrows survive.
		assert_eq!(sanitize("a < b and 3<4 -> c"), "a < b and 3<4 -> c");
	}
}

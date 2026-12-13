//! Cleaning captured text before an agent sees it.

use std::borrow::Cow;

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

#[inline]
fn is_unicode_word(c: char) -> bool {
	c.is_alphanumeric() || c == '_'
}

#[inline]
fn word_boundary_before_ascii(b: &[u8], i: usize) -> bool {
	i == 0 || !is_ascii_word(b[i - 1])
}

#[inline]
fn word_boundary_after_ascii(b: &[u8], i: usize) -> bool {
	i == b.len() || !is_ascii_word(b[i])
}

#[inline]
fn word_boundary_before_unicode(text: &str, i: usize) -> bool {
	text[..i]
		.chars()
		.next_back()
		.is_none_or(|c| !is_unicode_word(c))
}

#[inline]
fn word_boundary_after_unicode(text: &str, i: usize) -> bool {
	text[i..].chars().next().is_none_or(|c| !is_unicode_word(c))
}

#[inline]
fn is_b64url(b: u8) -> bool {
	b.is_ascii_alphanumeric() || b == b'_' || b == b'-'
}

#[inline]
fn is_pem_label_byte(b: u8) -> bool {
	b.is_ascii_uppercase() || b.is_ascii_digit() || b == b' '
}

#[inline]
fn is_bearer_token_byte(b: u8) -> bool {
	b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'~' | b'+' | b'/' | b'-')
}

#[inline]
fn is_ascii_ws(b: u8) -> bool {
	matches!(b, b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c)
}

#[inline]
fn take_while(b: &[u8], mut i: usize, pred: impl Fn(u8) -> bool) -> usize {
	while i < b.len() && pred(b[i]) {
		i += 1;
	}
	i
}

#[inline]
fn skip_unicode_ws(text: &str, i: usize) -> usize {
	let rest = &text[i..];
	for (off, ch) in rest.char_indices() {
		if !ch.is_whitespace() {
			return i + off;
		}
	}
	text.len()
}

/// Apply a single scanner pass that returns `(match_start, match_end,
/// keep_prefix_len)` starting at or after `from`, replacing `text[match_start +
/// keep_prefix_len .. match_end]` with `replacement`.
fn apply_scan(
	text: &str,
	replacement: &str,
	mut find_next: impl FnMut(&str, usize) -> Option<(usize, usize, usize)>,
) -> Option<String> {
	let mut out: Option<String> = None;
	let mut last = 0usize;
	let mut pos = 0usize;
	while let Some((start, end, keep_prefix)) = find_next(text, pos) {
		debug_assert!(start >= pos && end >= start + keep_prefix && end <= text.len());
		let buf = out.get_or_insert_with(|| String::with_capacity(text.len()));
		buf.push_str(&text[last..start + keep_prefix]);
		buf.push_str(replacement);
		last = end;
		pos = if end > pos { end } else { pos + 1 };
	}
	out.map(|mut buf| {
		buf.push_str(&text[last..]);
		buf
	})
}

/// Rule 0: `-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----[\s\S]*?(?:-----END [A-Z0-9
/// ]*PRIVATE KEY-----|$)`
fn find_private_key(text: &str, from: usize) -> Option<(usize, usize, usize)> {
	const BEGIN_PREFIX: &str = "-----BEGIN ";
	const KEY_SUFFIX: &str = "PRIVATE KEY-----";
	const END_PREFIX: &str = "-----END ";
	let b = text.as_bytes();
	let mut search = from;
	while let Some(rel) = text[search..].find(BEGIN_PREFIX) {
		let start = search + rel;
		let label_start = start + BEGIN_PREFIX.len();
		let mut p = label_start;
		while p < b.len() && is_pem_label_byte(b[p]) {
			if text[p..].starts_with(KEY_SUFFIX) {
				let body_start = p + KEY_SUFFIX.len();
				let mut end_search = body_start;
				while let Some(erel) = text[end_search..].find(END_PREFIX) {
					let estart = end_search + erel;
					let mut ep = estart + END_PREFIX.len();
					while ep < b.len() && is_pem_label_byte(b[ep]) {
						if text[ep..].starts_with(KEY_SUFFIX) {
							return Some((start, ep + KEY_SUFFIX.len(), 0));
						}
						ep += 1;
					}
					end_search = estart + END_PREFIX.len();
				}
				return Some((start, text.len(), 0));
			}
			p += 1;
		}
		search = label_start;
	}
	None
}

/// Rule 1: `(?-u)\beyJ[A-Za-z0-9_-]{8,}\.eyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,
/// }`
fn find_jwt(text: &str, from: usize) -> Option<(usize, usize, usize)> {
	let b = text.as_bytes();
	let mut search = from;
	while let Some(rel) = text[search..].find("eyJ") {
		let start = search + rel;
		if word_boundary_before_ascii(b, start) {
			let p1 = take_while(b, start + 3, is_b64url);
			if p1 - (start + 3) >= 8 && text[p1..].starts_with(".eyJ") {
				let s2 = p1 + 4;
				let p2 = take_while(b, s2, is_b64url);
				if p2 - s2 >= 8 && p2 < b.len() && b[p2] == b'.' {
					let s3 = p2 + 1;
					let p3 = take_while(b, s3, is_b64url);
					if p3 - s3 >= 8 {
						return Some((start, p3, 0));
					}
				}
			}
		}
		search = start + 3;
	}
	None
}

/// Rule 2: `(?-u)\b(?:AKIA|ASIA)[0-9A-Z]{16}\b`
fn find_aws_key(text: &str, from: usize) -> Option<(usize, usize, usize)> {
	let b = text.as_bytes();
	let len = b.len();
	let mut i = from;
	while i + 20 <= len {
		if b[i] == b'A'
			&& (b[i + 1] == b'K' || b[i + 1] == b'S')
			&& b[i + 2] == b'I'
			&& b[i + 3] == b'A'
			&& word_boundary_before_ascii(b, i)
			&& b[i + 4..i + 20]
				.iter()
				.all(|&c| c.is_ascii_digit() || c.is_ascii_uppercase())
			&& word_boundary_after_ascii(b, i + 20)
		{
			return Some((i, i + 20, 0));
		}
		i += 1;
	}
	None
}

/// Rule 3: `(?-u)\b(?:gh[pousr]_[A-Za-z0-9]{30,}|github_pat_[A-Za-z0-9_]{40,})`
fn find_github_token(text: &str, from: usize) -> Option<(usize, usize, usize)> {
	let b = text.as_bytes();
	let len = b.len();
	let mut i = from;
	while i + 34 <= len {
		if b[i] == b'g' && word_boundary_before_ascii(b, i) {
			if b[i + 1] == b'h'
				&& matches!(b[i + 2], b'p' | b'o' | b'u' | b's' | b'r')
				&& b[i + 3] == b'_'
			{
				let end = take_while(b, i + 4, |c| c.is_ascii_alphanumeric());
				if end - (i + 4) >= 30 {
					return Some((i, end, 0));
				}
			} else if text[i..].starts_with("github_pat_") {
				let end = take_while(b, i + 11, is_ascii_word);
				if end - (i + 11) >= 40 {
					return Some((i, end, 0));
				}
			}
		}
		i += 1;
	}
	None
}

/// Rule 4: `(?-u)\bsk-(?:ant-|proj-)?[A-Za-z0-9_-]{20,}`
fn find_sk_api_key(text: &str, from: usize) -> Option<(usize, usize, usize)> {
	let b = text.as_bytes();
	let mut search = from;
	while let Some(rel) = text[search..].find("sk-") {
		let start = search + rel;
		if word_boundary_before_ascii(b, start) {
			let after_sk = start + 3;
			let body = if text[after_sk..].starts_with("ant-") {
				after_sk + 4
			} else if text[after_sk..].starts_with("proj-") {
				after_sk + 5
			} else {
				after_sk
			};
			let end = take_while(b, body, is_b64url);
			if end - body >= 20 {
				return Some((start, end, 0));
			}
		}
		search = start + 3;
	}
	None
}

/// Rule 5: `(?-u)\b(?:sk|rk|pk)_(?:live|test)_[A-Za-z0-9]{16,}`
fn find_stripe_key(text: &str, from: usize) -> Option<(usize, usize, usize)> {
	let b = text.as_bytes();
	let len = b.len();
	let mut i = from;
	while i + 24 <= len {
		if matches!(b[i], b's' | b'r' | b'p')
			&& b[i + 1] == b'k'
			&& b[i + 2] == b'_'
			&& word_boundary_before_ascii(b, i)
			&& (text[i + 3..].starts_with("live_") || text[i + 3..].starts_with("test_"))
		{
			let end = take_while(b, i + 8, |c| c.is_ascii_alphanumeric());
			if end - (i + 8) >= 16 {
				return Some((i, end, 0));
			}
		}
		i += 1;
	}
	None
}

/// Rule 6: `(?-u)\bAIza[0-9A-Za-z_-]{35}`
fn find_google_api_key(text: &str, from: usize) -> Option<(usize, usize, usize)> {
	let b = text.as_bytes();
	let mut search = from;
	while let Some(rel) = text[search..].find("AIza") {
		let start = search + rel;
		if word_boundary_before_ascii(b, start)
			&& start + 39 <= b.len()
			&& b[start + 4..start + 39].iter().all(|&c| is_b64url(c))
		{
			return Some((start, start + 39, 0));
		}
		search = start + 4;
	}
	None
}

/// Rule 7: `(?-u)\bxox[abposr]-[A-Za-z0-9-]{10,}`
fn find_slack_token(text: &str, from: usize) -> Option<(usize, usize, usize)> {
	let b = text.as_bytes();
	let mut search = from;
	while let Some(rel) = text[search..].find("xox") {
		let start = search + rel;
		if word_boundary_before_ascii(b, start)
			&& start + 5 <= b.len()
			&& matches!(b[start + 3], b'a' | b'b' | b'p' | b'o' | b's' | b'r')
			&& b[start + 4] == b'-'
		{
			let end = take_while(b, start + 5, |c| c.is_ascii_alphanumeric() || c == b'-');
			if end - (start + 5) >= 10 {
				return Some((start, end, 0));
			}
		}
		search = start + 3;
	}
	None
}

/// Rule 8: `(?i-u)\bbearer\s+[A-Za-z0-9._~+/-]{16,}=*`
fn find_bearer(text: &str, from: usize) -> Option<(usize, usize, usize)> {
	let b = text.as_bytes();
	let len = b.len();
	let mut i = from;
	while i + 23 <= len {
		if (b[i] == b'b' || b[i] == b'B')
			&& b[i..i + 6].eq_ignore_ascii_case(b"bearer")
			&& word_boundary_before_ascii(b, i)
		{
			let ws_end = take_while(b, i + 6, is_ascii_ws);
			if ws_end > i + 6 {
				let tok_end = take_while(b, ws_end, is_bearer_token_byte);
				if tok_end - ws_end >= 16 {
					let end = take_while(b, tok_end, |c| c == b'=');
					return Some((i, end, 0));
				}
			}
		}
		i += 1;
	}
	None
}

/// Rule 9: `(?i)\b([a-z][a-z0-9+.-]*://)[^\s/:@]+:[^\s/@]+@`
fn find_url_credentials(text: &str, from: usize) -> Option<(usize, usize, usize)> {
	let b = text.as_bytes();
	let mut search = from;
	while let Some(rel) = text[search..].find("://") {
		let sep = search + rel;
		// Walk backward for the longest valid scheme `[a-z][a-z0-9+.-]*`
		// starting at a word boundary.
		let mut s = sep;
		while s > from
			&& (b[s - 1].is_ascii_alphanumeric() || matches!(b[s - 1], b'+' | b'.' | b'-'))
		{
			s -= 1;
		}
		while s < sep && !b[s].is_ascii_alphabetic() {
			s += 1;
		}
		if s < sep && word_boundary_before_unicode(text, s) {
			let user_start = sep + 3;
			let mut colon = None;
			for (off, ch) in text[user_start..].char_indices() {
				if ch == ':' {
					if off > 0 {
						colon = Some(user_start + off);
					}
					break;
				}
				if ch.is_whitespace() || ch == '/' || ch == '@' {
					break;
				}
			}
			if let Some(cpos) = colon {
				let pass_start = cpos + 1;
				for (off, ch) in text[pass_start..].char_indices() {
					if ch == '@' {
						if off > 0 {
							let end = pass_start + off + 1;
							let keep = user_start - s;
							return Some((s, end, keep));
						}
						break;
					}
					if ch.is_whitespace() || ch == '/' {
						break;
					}
				}
			}
		}
		search = sep + 3;
	}
	None
}

/// Rule 10: `(?i)\b(?:seed|recovery|mnemonic)\s*(?:phrase|words?)?\s*[:=]\s*(?:
/// [a-z]{3,8}\s+){11,23}[a-z]{3,8}\b`
fn find_seed_phrase(text: &str, from: usize) -> Option<(usize, usize, usize)> {
	let b = text.as_bytes();
	let len = b.len();
	let mut i = from;
	while i < len {
		let head_len = if b[i..].len() >= 4 && b[i..i + 4].eq_ignore_ascii_case(b"seed") {
			4
		} else if b[i..].len() >= 8
			&& (b[i..i + 8].eq_ignore_ascii_case(b"recovery")
				|| b[i..i + 8].eq_ignore_ascii_case(b"mnemonic"))
		{
			8
		} else {
			i += 1;
			continue;
		};
		if !word_boundary_before_unicode(text, i) {
			i += 1;
			continue;
		}
		let mut p = skip_unicode_ws(text, i + head_len);
		if p + 6 <= len && b[p..p + 6].eq_ignore_ascii_case(b"phrase") {
			p += 6;
		} else if p + 5 <= len && b[p..p + 5].eq_ignore_ascii_case(b"words") {
			p += 5;
		} else if p + 4 <= len && b[p..p + 4].eq_ignore_ascii_case(b"word") {
			p += 4;
		}
		p = skip_unicode_ws(text, p);
		if p < len && (b[p] == b':' || b[p] == b'=') {
			p = skip_unicode_ws(text, p + 1);
			let mut words = 0usize;
			let mut last_end = None;
			let mut cur = p;
			while words < 24 {
				let wstart = cur;
				let wend = take_while(b, wstart, |c| c.is_ascii_alphabetic());
				let wlen = wend - wstart;
				if !(3..=8).contains(&wlen) {
					break;
				}
				words += 1;
				if words >= 12 && word_boundary_after_unicode(text, wend) {
					last_end = Some(wend);
				}
				let next = skip_unicode_ws(text, wend);
				if next == wend {
					break;
				}
				cur = next;
			}
			if let Some(end) = last_end {
				return Some((i, end, 0));
			}
		}
		i += 1;
	}
	None
}

fn match_assignment_key(b: &[u8], i: usize) -> Option<usize> {
	const KEYS: &[&[u8]] = &[
		b"client_secret",
		b"client-secret",
		b"clientsecret",
		b"access_key",
		b"access-key",
		b"accesskey",
		b"password",
		b"api_key",
		b"api-key",
		b"apikey",
		b"passwd",
		b"secret",
		b"token",
		b"pwd",
	];
	let rest = &b[i..];
	for key in KEYS {
		if rest.len() >= key.len() && rest[..key.len()].eq_ignore_ascii_case(key) {
			return Some(key.len());
		}
	}
	None
}

/// Rule 11: `(?i)\b(password|passwd|pwd|secret|token|api[_-]?key|access[_-]?
/// key|client[_-]?secret)\b(\s*[:=]\s*)["']?[^\s"']{6,}`
fn find_assignment_secret(text: &str, from: usize) -> Option<(usize, usize, usize)> {
	let b = text.as_bytes();
	let len = b.len();
	let mut i = from;
	while i < len {
		if matches!(
			b[i],
			b'p' | b'P' | b's' | b'S' | b't' | b'T' | b'a' | b'A' | b'c' | b'C'
		) && let Some(klen) = match_assignment_key(b, i)
			&& word_boundary_before_unicode(text, i)
			&& word_boundary_after_unicode(text, i + klen)
		{
			let sep_pos = skip_unicode_ws(text, i + klen);
			if sep_pos < len && (b[sep_pos] == b':' || b[sep_pos] == b'=') {
				let val_start = skip_unicode_ws(text, sep_pos + 1);
				let mut cur = val_start;
				if cur < len && (b[cur] == b'"' || b[cur] == b'\'') {
					cur += 1;
				}
				let mut chars = 0usize;
				let mut end = cur;
				for (off, ch) in text[cur..].char_indices() {
					if ch.is_whitespace() || ch == '"' || ch == '\'' {
						break;
					}
					chars += 1;
					end = cur + off + ch.len_utf8();
				}
				if chars >= 6 {
					let keep = val_start - i;
					return Some((i, end, keep));
				}
			}
		}
		i += 1;
	}
	None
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

	macro_rules! run_rule {
		($cond:expr, $rep:expr, $finder:expr) => {
			if $cond && let Some(replaced) = apply_scan(&out, $rep, $finder) {
				out = Cow::Owned(replaced);
				matched_any = true;
			}
		};
	}

	// Order matters: broad assignment rule runs last so specific kinds win.
	run_rule!(
		out.len() >= 27
			&& (flags & (FLAG_DASH | FLAG_CAP_B)) == (FLAG_DASH | FLAG_CAP_B)
			&& out.contains("-----BEGIN"),
		"[redacted:private_key]",
		find_private_key
	);
	run_rule!(
		out.len() >= 35
			&& (flags & (FLAG_CAP_J | FLAG_DOT)) == (FLAG_CAP_J | FLAG_DOT)
			&& out.contains("eyJ"),
		"[redacted:jwt]",
		find_jwt
	);
	run_rule!(
		out.len() >= 20
			&& (flags & FLAG_CAP_A) != 0
			&& (out.contains("AKIA") || out.contains("ASIA")),
		"[redacted:aws_key]",
		find_aws_key
	);
	run_rule!(
		out.len() >= 34
			&& (flags & (FLAG_UNDER | FLAG_H)) == (FLAG_UNDER | FLAG_H)
			&& (out.contains("github_pat_")
				|| out.contains("ghp_")
				|| out.contains("gho_")
				|| out.contains("ghu_")
				|| out.contains("ghs_")
				|| out.contains("ghr_")),
		"[redacted:github_token]",
		find_github_token
	);
	run_rule!(
		out.len() >= 23
			&& (flags & (FLAG_DASH | FLAG_K)) == (FLAG_DASH | FLAG_K)
			&& out.contains("sk-"),
		"[redacted:api_key]",
		find_sk_api_key
	);
	run_rule!(
		out.len() >= 24
			&& (flags & FLAG_UNDER) != 0
			&& (out.contains("_live_") || out.contains("_test_")),
		"[redacted:api_key]",
		find_stripe_key
	);
	run_rule!(
		out.len() >= 39 && (flags & FLAG_CAP_A) != 0 && out.contains("AIza"),
		"[redacted:api_key]",
		find_google_api_key
	);
	run_rule!(
		out.len() >= 15
			&& (flags & (FLAG_DASH | FLAG_X)) == (FLAG_DASH | FLAG_X)
			&& out.contains("xox"),
		"[redacted:slack_token]",
		find_slack_token
	);
	run_rule!(
		out.len() >= 23 && (flags & FLAG_B_CI) != 0 && contains_ascii_ci(out.as_bytes(), b"bearer"),
		"[redacted:bearer]",
		find_bearer
	);
	run_rule!(
		out.len() >= 8
			&& (flags & (FLAG_COLON | FLAG_AT)) == (FLAG_COLON | FLAG_AT)
			&& out.contains("://"),
		"[redacted:url_credentials]@",
		find_url_credentials
	);
	run_rule!(
		out.len() >= 50
			&& (flags & (FLAG_COLON | FLAG_EQ)) != 0
			&& (contains_ascii_ci(out.as_bytes(), b"seed")
				|| contains_ascii_ci(out.as_bytes(), b"recovery")
				|| contains_ascii_ci(out.as_bytes(), b"mnemonic")),
		"[redacted:seed_phrase]",
		find_seed_phrase
	);
	run_rule!(
		out.len() >= 10
			&& (flags & (FLAG_COLON | FLAG_EQ)) != 0
			&& (contains_ascii_ci(out.as_bytes(), b"pass")
				|| contains_ascii_ci(out.as_bytes(), b"pwd")
				|| contains_ascii_ci(out.as_bytes(), b"secret")
				|| contains_ascii_ci(out.as_bytes(), b"token")
				|| contains_ascii_ci(out.as_bytes(), b"key")),
		"[redacted:secret]",
		find_assignment_secret
	);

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
			(concat!("key ASIA", "1234567890ABCDEF here"), "aws_key"),
			(
				concat!("token gh", "p_abcdefghijklmnopqrstuvwxyz0123456789"),
				"github_token",
			),
			(
				concat!(
					"token github_pat_",
					"0123456789abcdefghijklmnopqrstuvwxyzABCD"
				),
				"github_token",
			),
			(
				concat!("export KEY=sk-", "ant-api03-abcdefghijklmnopqrstuvwx"),
				"api_key",
			),
			(
				concat!("key sk-", "proj-abcdefghijklmnopqrstuvwxyz1234"),
				"api_key",
			),
			("Authorization: Bearer abcdefghijklmnop1234==", "bearer"),
			(concat!("sk_", "live_", "0000000000000000aaaa"), "api_key"),
			(concat!("rk_", "test_", "0000000000000000bbbb"), "api_key"),
			(
				concat!("AIza", "SyDaGmWKa4JsXZ-HjGw7ISLn_3namBGewQe"),
				"api_key",
			),
			(concat!("slack xox", "b-1234567890-abcdef"), "slack_token"),
			(
				"eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.\
				 dozjgNryP4J3jVmNHl0w5N_XgL0n3I9PlFUP0THsR8U",
				"jwt",
			),
			(
				"seed phrase: alpha bravo charlie delta echo foxtrot golf hotel india juliet kilo \
				 lima",
				"seed_phrase",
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
			redact_secrets("api_key: \"supersecretvalue\""),
			"api_key: [redacted:secret]\""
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
		let unterminated = "a\n-----BEGIN PRIVATE KEY-----\nabc";
		assert_eq!(redact_secrets(unterminated), "a\n[redacted:private_key]");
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

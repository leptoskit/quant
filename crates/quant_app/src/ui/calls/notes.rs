//! Extractive notes. A point is an index into the actual speech, so even
//! a misclassified statement can always be read in its original context.

use std::collections::HashSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
	Key,
	Decision,
	Action,
	Question,
}

/// Speech recognizers sometimes return a whole call without punctuation.
/// Bound the length of each passage without losing words or splitting UTF-8.
pub(super) fn passages(text: &str) -> Vec<String> {
	let mut parts = Vec::new();
	for line in text.lines() {
		let mut part = String::new();
		for word in line.split_whitespace() {
			if !part.is_empty() {
				part.push(' ');
			}
			part.push_str(word);
			if part.len() >= 320 || word.ends_with(['.', '?', '!', '。', '？', '！']) {
				parts.push(std::mem::take(&mut part));
			}
		}
		if !part.is_empty() {
			parts.push(part);
		}
	}
	parts
}

fn classify(line: &str) -> Kind {
	if line.ends_with(['?', '？']) {
		return Kind::Question;
	}
	let lower = format!(" {} ", line.to_lowercase().replace('’', "'"));
	let has = |phrases: &[&str]| phrases.iter().any(|phrase| lower.contains(phrase));
	if has(&[
		" we agreed ",
		" we decided ",
		" the decision is ",
		" we chose ",
		" agreed to ",
		" we settled on ",
		" we've decided ",
	]) {
		Kind::Decision
	} else if has(&[
		" i'll ",
		" i will ",
		" we'll ",
		" we will ",
		" will send ",
		" will share ",
		" will follow up ",
		" will check ",
		" action item ",
		" i can take ",
		" i need to ",
	]) {
		Kind::Action
	} else {
		Kind::Key
	}
}

/// Prefer substantive statements with specifics over greetings. Keep a
/// small number per section and restore source order within each section.
pub(super) fn highlights(parts: &[String]) -> Vec<(Kind, Vec<usize>)> {
	let mut seen = HashSet::new();
	let mut candidates = Vec::new();
	for (index, line) in parts.iter().enumerate() {
		let lower = line.to_lowercase();
		if !seen.insert(lower.clone()) {
			continue;
		}
		let kind = classify(line);
		let words = line.split_whitespace().count();
		if kind == Kind::Key && words < 5 {
			continue;
		}
		let specific = lower.contains(|c: char| c.is_ascii_digit())
			|| [
				"priority", "goal", "risk", "blocked", "deadline", "budget", "target", "launch",
			]
			.iter()
			.any(|word| lower.contains(word));
		let score = words.min(20) + if specific { 20 } else { 0 };
		candidates.push((kind, index, score));
	}
	let mut groups = Vec::new();
	for kind in [Kind::Key, Kind::Decision, Kind::Action, Kind::Question] {
		let mut matches: Vec<_> = candidates.iter().filter(|(k, ..)| *k == kind).collect();
		matches.sort_by_key(|(_, _, score)| std::cmp::Reverse(*score));
		let mut chosen: Vec<_> = matches
			.iter()
			.take(if kind == Kind::Key { 2 } else { 4 })
			.map(|(_, i, _)| *i)
			.collect();
		if !chosen.is_empty() {
			chosen.sort_unstable();
			groups.push((kind, chosen));
		}
	}
	groups
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn notes_keep_exact_evidence_and_do_not_turn_questions_into_commitments() {
		let text = "Hello!\nWe agreed on Friday. I’ll send the plan. We agreed on Friday. Will we \
		            follow up?\nThe budget is now $2.50 per person.";
		let parts = passages(text);
		assert_eq!(parts.len(), 6);
		assert_eq!(
			highlights(&parts),
			vec![
				(Kind::Key, vec![5]),
				(Kind::Decision, vec![1]),
				(Kind::Action, vec![2]),
				(Kind::Question, vec![4])
			]
		);
		assert!(highlights(&passages("  ")).is_empty());
	}

	#[test]
	fn unpunctuated_speech_survives_beyond_the_history_limit() {
		let text = "café in Zürich with 李 ".repeat(800);
		let parts = passages(&text);
		assert!(parts.len() > 20);
		assert_eq!(parts.join(" "), text.trim());
	}
}

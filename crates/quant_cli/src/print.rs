//! Human-readable output.

use std::io::BufWriter;
use std::io::Write;

use jiff::Timestamp;
use jiff::tz::TimeZone;
use quant_api::Audit;
use quant_api::ClientView;
use quant_api::Durations;
use quant_api::History;
use quant_api::Me;
use quant_api::Overview;
use quant_api::OwnerDeviceView;
use quant_api::QuestionTrail;
use quant_api::QuestionView;
use quant_api::Records;
use quant_api::Series;
use quant_api::SessionSource;
use quant_api::Status;
use quant_api::StreamAccess;

fn with_stdout(f: impl FnOnce(&mut BufWriter<std::io::StdoutLock<'_>>, &TimeZone)) {
	let tz = TimeZone::system();
	let stdout = std::io::stdout();
	let mut out = BufWriter::new(stdout.lock());
	f(&mut out, &tz);
	let _ = out.flush();
}

fn local(t: Timestamp, tz: &TimeZone) -> String {
	t.to_zoned(tz.clone())
		.strftime("%Y-%m-%d %H:%M:%S")
		.to_string()
}

/// Collapse runs of whitespace and truncate to at most `width` Unicode scalar
/// values in O(width) time without allocating the full flattened string first.
fn short(text: &str, width: usize) -> String {
	if width == 0 {
		return String::new();
	}
	let mut out = String::with_capacity(width.min(text.len()));
	let mut chars = 0usize;
	let mut first_word = true;
	let mut truncated = false;
	for word in text.split_whitespace() {
		if !first_word {
			if chars + 1 > width {
				truncated = true;
				break;
			}
			out.push(' ');
			chars += 1;
		}
		first_word = false;
		for ch in word.chars() {
			if chars == width {
				truncated = true;
				break;
			}
			out.push(ch);
			chars += 1;
		}
		if truncated {
			break;
		}
	}
	if truncated {
		let _ = out.pop();
		out.push('…');
	}
	out
}

fn duration(seconds: f64) -> String {
	#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
	let total = seconds.round().max(0.0) as u64;
	match total {
		0..60 => format!("{total}s"),
		60..3600 => format!("{}m", total / 60),
		_ => format!("{}h {:02}m", total / 3600, (total % 3600) / 60),
	}
}

pub fn clients(clients: &[ClientView]) {
	with_stdout(|out, tz| {
		if clients.is_empty() {
			let _ = writeln!(out, "No clients.");
		}
		for client in clients {
			let _ = writeln!(
				out,
				"{}  {:<9} {:?}  {} ({:?})",
				client.pairing_code,
				format!("{:?}", client.status).to_lowercase(),
				client.kind,
				client.name,
				client.id
			);
			if let Some(agent) = &client.agent {
				let _ = writeln!(out, "    agent: {}", agent.summary());
			}
			if let Some(grant) = &client.grant {
				let _ = writeln!(out, "    scopes: {}", grant.scopes.to_strings().join(", "));
				if let Some(lookback) = grant.lookback {
					let _ = writeln!(out, "    lookback: {}", duration(lookback.as_secs_f64()));
				}
				if let Some(expiry) = grant.expires_at {
					let _ = writeln!(out, "    expires: {}", local(expiry, tz));
				}
				let _ = writeln!(
					out,
					"    limits: {}/min, {} records/h, {} questions/h, {} MB/day{}",
					grant.limits.requests_per_minute,
					grant.limits.records_per_hour,
					grant.limits.questions_per_hour,
					grant.limits.bytes_per_day / (1024 * 1024),
					if grant.unredacted { ", unredacted" } else { "" }
				);
			} else if !client.requested.is_empty() {
				let _ = writeln!(out, "    asked for: {}", client.requested.join(", "));
			}
			if let Some(seen) = client.last_seen {
				let _ = writeln!(out, "    last seen: {}", local(seen, tz));
			}
		}
	});
}

pub fn status(status: &Status) {
	with_stdout(|out, tz| {
		let _ = writeln!(out, "quantd {} — vault {}", status.version, status.vault_id);
		let _ = writeln!(out, "running since {}", local(status.started_at, tz));
		let _ = writeln!(
			out,
			"session opened with {}",
			match status.session {
				SessionSource::Passphrase => "the passphrase",
				SessionSource::Device => "an owner device",
			}
		);
		let _ = writeln!(
			out,
			"{} active grants, {} pairings waiting",
			status.active_grants, status.pending_clients
		);
		match status.paused {
			Some(quant_api::Paused::Until(until)) => {
				let _ = writeln!(out, "capture paused until {}", local(until, tz));
			}
			Some(quant_api::Paused::UntilResumed) => {
				let _ = writeln!(out, "capture paused until resumed");
			}
			None => {}
		}
		for source in &status.capture {
			let _ = writeln!(
				out,
				"  {:<9} {:<8} {:>8} captured{}{}",
				source.source,
				if source.running { "running" } else { "stopped" },
				source.captured,
				source
					.last
					.map(|t| format!(", last {}", local(t, tz)))
					.unwrap_or_default(),
				source
					.detail
					.as_ref()
					.map(|d| format!(" — {d}"))
					.unwrap_or_default(),
			);
		}
	});
}

fn write_owner_device(out: &mut impl Write, tz: &TimeZone, device: &OwnerDeviceView) {
	let _ = writeln!(
		out,
		"{}  {:<8} {:<22} {} ({})",
		device.fingerprint,
		if device.revoked_at.is_some() {
			"revoked"
		} else {
			"active"
		},
		device.policy.as_str(),
		device.label,
		device.id
	);
	if let Some(used) = device.last_used {
		let _ = writeln!(out, "    last used: {}", local(used, tz));
	}
}

/// One enrolled owner device, for the owner.
pub fn owner_device(device: &OwnerDeviceView) {
	with_stdout(|out, tz| write_owner_device(out, tz, device));
}

/// The enrolled owner devices, for the owner.
pub fn owner_devices(devices: &[OwnerDeviceView]) {
	with_stdout(|out, tz| {
		if devices.is_empty() {
			let _ = writeln!(
				out,
				"No owner devices. `quant owner devices add …` enrols one."
			);
		}
		for device in devices {
			write_owner_device(out, tz, device);
		}
	});
}

pub fn audit(audit: &Audit) {
	with_stdout(|out, tz| {
		for entry in &audit.entries {
			audit_entry(out, tz, entry);
		}
		match (audit.chain_ok, audit.chain_len) {
			(Some(true), Some(n)) => {
				let _ = writeln!(out, "\nAudit chain intact ({n} entries).");
			}
			(Some(false), _) => {
				let _ = writeln!(
					out,
					"\nWARNING: the audit chain does not verify; entries were altered or removed."
				);
			}
			_ => {}
		}
	});
}

/// One audit entry, with the purpose, question, and model it carried.
fn audit_entry(out: &mut impl Write, tz: &TimeZone, entry: &quant_access::audit::AuditEntry) {
	let actor = match &entry.actor {
		quant_access::audit::Actor::Owner => "owner".to_owned(),
		quant_access::audit::Actor::System => "system".to_owned(),
		quant_access::audit::Actor::Client { client, .. } => client.to_string(),
		quant_access::audit::Actor::Unknown { claimed } => {
			format!("unknown({})", claimed.as_deref().unwrap_or("?"))
		}
	};
	let outcome = match &entry.outcome {
		quant_access::audit::Outcome::Allowed { records, bytes } => {
			format!("ok {records} rec {bytes} B")
		}
		quant_access::audit::Outcome::Denied { reason } => format!("DENIED {reason}"),
		quant_access::audit::Outcome::Failed => "failed".to_owned(),
	};
	let _ = writeln!(
		out,
		"{:>6} {}  {:<16} {:<38} {:<20} {}",
		entry.seq,
		local(entry.at, tz),
		entry.action,
		actor,
		short(&entry.target, 20),
		outcome
	);
	if let Some(purpose) = &entry.purpose {
		let _ = writeln!(out, "       why: {purpose}");
	}
	if let Some(model) = &entry.model {
		let _ = writeln!(out, "       model: {model}");
	}
}

pub fn me(me: &Me) {
	with_stdout(|out, _| {
		let _ = writeln!(out, "{} ({:?}) — {:?}", me.name, me.client, me.status);
		if let Some(grant) = &me.grant {
			let _ = writeln!(out, "scopes: {}", grant.scopes.to_strings().join(", "));
		}
	});
}

pub fn streams(streams: &[StreamAccess]) {
	with_stdout(|out, _| {
		for stream in streams {
			let _ = writeln!(
				out,
				"{:<24} {:<8} {}",
				stream.spec.id,
				format!("{:?}", stream.level).to_lowercase(),
				stream.spec.description
			);
		}
	});
}

pub fn overview(overview: &Overview) {
	with_stdout(|out, tz| {
		let _ = writeln!(
			out,
			"{} → {}",
			local(overview.from, tz),
			local(overview.to, tz)
		);
		if overview.streams.is_empty() {
			let _ = writeln!(out, "Nothing captured that this client may see.");
		}
		for item in &overview.streams {
			let _ = writeln!(
				out,
				"{:<24} {:>9}  {} → {}",
				item.stream,
				item.count,
				local(item.first, tz),
				local(item.last, tz)
			);
		}
	});
}

pub fn records(records: &Records) {
	with_stdout(|out, tz| {
		for record in &records.records {
			let text = record
				.snippet
				.as_deref()
				.or(record.text.as_deref())
				.unwrap_or_default();
			let app = record
				.data
				.get("app")
				.and_then(|v| v.as_str())
				.unwrap_or_default();
			let span = record
				.end
				.map(|end| {
					format!(
						" ({})",
						duration(end.duration_since(record.start).as_secs_f64())
					)
				})
				.unwrap_or_default();
			let _ = writeln!(
				out,
				"{}{span}  {:<18} {:<12} {}",
				local(record.start, tz),
				record.stream,
				short(app, 12),
				short(text, 90)
			);
		}
		if records.truncated {
			let _ = writeln!(out, "… more matched; narrow the range or raise --limit.");
		}
		if !records.withheld.is_empty() {
			let _ = writeln!(
				out,
				"Not readable at record level with this grant: {}",
				records.withheld.join(", ")
			);
		}
	});
}

pub fn history(history: &History) {
	with_stdout(|out, tz| {
		for record in &history.records {
			let text = record
				.snippet
				.as_deref()
				.or(record.text.as_deref())
				.unwrap_or_default();
			let app = record
				.data
				.get("app")
				.and_then(|v| v.as_str())
				.unwrap_or_default();
			let _ = writeln!(
				out,
				"{}  {}  {:<18} {:<12} {}",
				record.id,
				local(record.start, tz),
				record.stream,
				short(app, 12),
				short(text, 70)
			);
		}
		if history.records.is_empty() {
			let _ = writeln!(out, "Nothing captured in this range.");
		}
		if history.truncated {
			let _ = writeln!(out, "… more matched; narrow the range or raise --limit.");
		}
		if !history.counts.is_empty() {
			let counts: Vec<String> = history
				.counts
				.iter()
				.map(|tally| format!("{} {}", tally.count, tally.stream))
				.collect();
			let _ = writeln!(out, "In range: {}", counts.join(", "));
		}
	});
}

pub fn series(series: &Series) {
	with_stdout(|out, tz| {
		if let Some(note) = &series.note {
			let _ = writeln!(out, "note: {note}");
		}
		for bucket in &series.buckets {
			let _ = write!(out, "{}", local(bucket.start, tz));
			for (name, s) in &bucket.channels {
				let _ = write!(
					out,
					"  {name} {:.1} ({:.1}–{:.1}, n={})",
					s.mean, s.min, s.max, s.count
				);
			}
			let _ = writeln!(out);
		}
		for batch in &series.batches {
			for (t, row) in batch.rows() {
				let _ = write!(out, "{} ", local(t, tz));
				for (c, v) in batch.channels.iter().zip(row) {
					let _ = write!(out, " {c}={v}");
				}
				let _ = writeln!(out);
			}
		}
	});
}

pub fn durations(durations: &Durations) {
	with_stdout(|out, tz| {
		for item in &durations.items {
			let _ = writeln!(
				out,
				"{}  {:<28} {:>10}  ({} spans)",
				local(item.start, tz),
				item.group.as_deref().unwrap_or("—"),
				duration(item.seconds),
				item.count
			);
		}
	});
}

fn write_claim(out: &mut impl Write, claim: &quant_core::Claim) {
	let classes: Vec<String> = claim
		.classes
		.iter()
		.map(|class| format!("[{class}]"))
		.collect();
	let _ = writeln!(
		out,
		"{}  {:<11} {:<16} {:<10} {:>4} {}\"{}\"",
		claim.id,
		claim.status.as_str(),
		claim.authority.as_str(),
		claim.kind.as_str(),
		format!("{:.0}%", claim.confidence * 100.0),
		classes.join(" "),
		short(&claim.statement, 90)
	);
	if let Some(topic) = &claim.topic {
		let _ = writeln!(out, "    topic: {topic}");
	}
	if let Some(by) = claim.superseded_by {
		let _ = writeln!(out, "    superseded by {by}");
	}
}

/// One claim, for the owner.
pub fn claim(claim: &quant_core::Claim) {
	with_stdout(|out, _| write_claim(out, claim));
}

/// Claims, for the owner's list and profile.
pub fn claims(claims: &[quant_core::Claim]) {
	with_stdout(|out, _| {
		if claims.is_empty() {
			let _ = writeln!(out, "No claims yet. `quant tell \"…\"` states one.");
		}
		for claim in claims {
			write_claim(out, claim);
		}
	});
}

fn write_question(out: &mut impl Write, tz: &TimeZone, question: &QuestionView) {
	let _ = writeln!(
		out,
		"{}  {}  {:<9} {}",
		question.id,
		local(question.asked_at, tz),
		question.status.as_str(),
		short(&question.question, 80)
	);
	let _ = writeln!(out, "    why: {}", short(&question.purpose, 120));
	if let Some(model) = &question.model {
		let _ = writeln!(out, "    model: {model}");
	}
	let _ = writeln!(
		out,
		"    served: {} records, {}",
		question.records,
		duration_bytes(question.bytes)
	);
	if let Some(answered) = question.answered_at {
		let _ = writeln!(out, "    answered: {}", local(answered, tz));
	}
	if let Some(answer) = &question.answer {
		let _ = writeln!(out, "    answer: {}", short(answer, 120));
	}
}

/// The questions agents asked, recent first.
pub fn questions(questions: &[QuestionView]) {
	with_stdout(|out, tz| {
		if questions.is_empty() {
			let _ = writeln!(out, "No agent has asked a question yet.");
		}
		for question in questions {
			write_question(out, tz, question);
		}
	});
}

/// One question's full trail: what was asked, what was answered, and every
/// read that served it.
pub fn question_trail(trail: &QuestionTrail) {
	with_stdout(|out, tz| {
		write_question(out, tz, &trail.question);
		if let Some(answer) = &trail.question.answer {
			let _ = writeln!(out, "\nAnswer:\n{answer}");
		}
		for citation in &trail.question.citations {
			let _ = writeln!(out, "  cites {citation}");
		}
		if trail.entries.is_empty() {
			let _ = writeln!(out, "\nNo reads were recorded under this question.");
			return;
		}
		let _ = writeln!(out, "\nWhat was requested under this question:");
		for entry in &trail.entries {
			audit_entry(out, tz, entry);
		}
	});
}

/// A byte count, short enough for a table.
fn duration_bytes(bytes: u64) -> String {
	if bytes < 1024 {
		format!("{bytes} B")
	} else if bytes < 1024 * 1024 {
		format!("{} KB", bytes / 1024)
	} else {
		format!("{} MB", bytes / (1024 * 1024))
	}
}

/// The on-device learning settings, for the owner.
pub fn learn_config(config: &serde_json::Value) {
	with_stdout(|out, _| {
		if config == &serde_json::Value::Null
			|| config.as_object().is_some_and(serde_json::Map::is_empty)
		{
			let _ = writeln!(out, "On-device learning is off.");
			let _ = writeln!(
				out,
				"`quant learn set --embed-endpoint http://127.0.0.1:11434 …` turns it on."
			);
			return;
		}
		if let Some(embed) = config.get("embed").and_then(serde_json::Value::as_object) {
			let _ = writeln!(
				out,
				"embeddings: {} ({}) {} dims",
				embed
					.get("endpoint")
					.and_then(serde_json::Value::as_str)
					.unwrap_or("?"),
				embed
					.get("model")
					.and_then(serde_json::Value::as_str)
					.unwrap_or("?"),
				embed
					.get("dims")
					.map_or_else(|| "?".into(), serde_json::Value::to_string),
			);
		} else {
			let _ = writeln!(out, "embeddings: off");
		}
		if let Some(extract) = config.get("extract").and_then(serde_json::Value::as_object) {
			let _ = writeln!(
				out,
				"extraction: {} ({}) — {} calls/day, {} claims/run",
				extract
					.get("endpoint")
					.and_then(serde_json::Value::as_str)
					.unwrap_or("?"),
				extract
					.get("model")
					.and_then(serde_json::Value::as_str)
					.unwrap_or("?"),
				extract
					.get("calls_per_day")
					.map_or_else(|| "?".into(), serde_json::Value::to_string),
				extract
					.get("claims_per_run")
					.map_or_else(|| "?".into(), serde_json::Value::to_string),
			);
		} else {
			let _ = writeln!(out, "extraction: off");
		}
		if let Some(streams) = config.get("streams").and_then(serde_json::Value::as_array) {
			let _ = writeln!(
				out,
				"learns from: {}",
				streams
					.iter()
					.filter_map(serde_json::Value::as_str)
					.collect::<Vec<_>>()
					.join(", ")
			);
		}
	});
}

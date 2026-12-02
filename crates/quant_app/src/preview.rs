//! Synthetic, disconnected data for reviewing the real native interface.

use std::sync::Arc;

use leptoskit::prelude::GetUntracked;
use leptoskit::prelude::RwSignal;
use leptoskit::prelude::Set;
use leptoskit::prelude::Update;
use quant_model::AuditRow;
use quant_model::Command;
use quant_model::GrantRow;
use quant_model::HistoryFilter;
use quant_model::HistoryKind;
use quant_model::HistoryQuery;
use quant_model::HistoryRow;
use quant_model::HistoryView;
use quant_model::Link;
use quant_model::Moment;
use quant_model::Notice;
use quant_model::OwnerView;
use quant_model::PendingClient;
use quant_model::QuestionRow;
use quant_model::Reply;
use quant_model::ReplyData;
use quant_model::Snapshot;
use quant_model::SourceRow;

use crate::ui::HistoryPanel;
use crate::ui::PhonePanel;
use crate::ui::State;

pub(crate) fn state() -> State {
	let data = snapshot();
	let owner = data.owner.clone();
	let signal = RwSignal::new(data);
	let phone = RwSignal::new(PhonePanel::Closed);
	let history = RwSignal::new(HistoryPanel::default());
	let rows = RwSignal::new(history_rows());
	let mut state = State::new(Arc::new(move |command| {
		match &command {
			Command::History(query) => {
				let view = history_view(query, &rows.get_untracked());
				crate::ui::finish_history(
					history,
					Reply {
						ok: true,
						error: None,
						data: Some(ReplyData::History(view)),
					},
				);
				return;
			}
			Command::Forget { ids } => {
				rows.update(|rows| rows.retain(|row| !row.ids.iter().any(|id| ids.contains(id))));
			}
			Command::ForgetSpan(_) => rows.set(Vec::new()),
			_ => {}
		}
		if matches!(command, Command::Forget { .. } | Command::ForgetSpan(_)) {
			let query = history.get_untracked().query;
			let view = history_view(&query, &rows.get_untracked());
			crate::ui::finish_history(
				history,
				Reply {
					ok: true,
					error: None,
					data: Some(ReplyData::History(view)),
				},
			);
		}
		if matches!(command, Command::PhoneLink) {
			phone.set(PhonePanel::Unavailable(
				"Preview only · connect to a live Quant daemon to generate a pairing link.".into(),
			));
			return;
		}
		signal.update(|data| {
			match command {
				Command::Pause { .. } => {
					data.paused = true;
					data.headline = "Capture paused · take your time".into();
				}
				Command::Resume => {
					data.paused = false;
					data.headline = "Recording quietly · 4 sources active".into();
				}
				Command::Lock => data.owner = None,
				Command::Unlock { .. } => data.owner.clone_from(&owner),
				Command::OpenAtLogin { enabled } => data.opens_at_login = Some(enabled),
				_ => {}
			}
			data.version += 1;
			data.notice = Some(Notice {
				text: "Preview only · no vault data or settings were changed.".into(),
				error: false,
			});
		});
	}));
	state.snapshot = signal;
	state.phone = phone;
	state.history = history;
	state
}

/// Illustrative history: a morning of speech, a call, screens and a walk.
fn history_rows() -> Vec<HistoryRow> {
	let row = |id: &str,
	           kind: HistoryKind,
	           title: &str,
	           time: &str,
	           duration: Option<&str>,
	           text: Option<&str>,
	           source: Option<&str>,
	           hour: u8| {
		HistoryRow {
			ids: vec![id.into()],
			kind,
			title: title.into(),
			time: time.into(),
			duration: duration.map(Into::into),
			text: text.map(Into::into),
			source: source.map(Into::into),
			hour,
		}
	};
	let mut screens = row(
		"h4",
		HistoryKind::Screen,
		"Notes · 6 screenshots",
		"10:02 – 10:20",
		None,
		Some("Weekly plan: finish the onboarding copy, then the budget review."),
		None,
		10,
	);
	screens.ids = (0..6).map(|n| format!("h4-{n}")).collect();
	vec![
		row(
			"h1",
			HistoryKind::Speech,
			"Speech",
			"11:48",
			Some("2 min"),
			Some("Let's keep the first version small and see how it feels after a week."),
			None,
			11,
		),
		row(
			"h2",
			HistoryKind::Call,
			"Call on FaceTime",
			"11:05",
			Some("24 min"),
			Some("…so the plan is to ship on Friday and review it together on Monday."),
			None,
			11,
		),
		row(
			"h3",
			HistoryKind::Moment,
			"A good idea, before it slips away",
			"10:42",
			Some("5 min"),
			Some("What if the best memory is the one you don't have to think about keeping?"),
			None,
			10,
		),
		screens,
		row(
			"h5",
			HistoryKind::Place,
			"Location",
			"08:40",
			None,
			Some("Walked 2.1 km along the canal"),
			Some("Phone"),
			8,
		),
	]
}

fn history_view(query: &HistoryQuery, rows: &[HistoryRow]) -> HistoryView {
	let wanted = |row: &HistoryRow| {
		let kind = match query.filter {
			HistoryFilter::All => true,
			HistoryFilter::Audio => {
				matches!(
					row.kind,
					HistoryKind::Speech | HistoryKind::Call | HistoryKind::Moment
				)
			}
			HistoryFilter::Calls => row.kind == HistoryKind::Call,
			HistoryFilter::Screens => row.kind == HistoryKind::Screen,
			HistoryFilter::Apps => row.kind == HistoryKind::App,
			HistoryFilter::Places => row.kind == HistoryKind::Place,
			HistoryFilter::Other => matches!(row.kind, HistoryKind::Note | HistoryKind::Reading),
		};
		let search = query.search.trim().to_lowercase();
		let text = search.is_empty()
			|| row
				.text
				.as_deref()
				.is_some_and(|text| text.to_lowercase().contains(&search));
		let hour = query.hour.is_none_or(|hour| hour == row.hour);
		kind && text && hour && query.day == 0
	};
	let shown: Vec<HistoryRow> = rows.iter().filter(|row| wanted(row)).cloned().collect();
	let mut hours = vec![0; 12];
	for row in rows {
		if let Some(count) = hours.get_mut(usize::from(row.hour)) {
			*count += u32::try_from(row.ids.len() * 7).unwrap_or(0);
		}
	}
	HistoryView {
		query: query.clone(),
		day_label: match query.day {
			0 => "Today".into(),
			1 => "Yesterday".into(),
			n => format!("{n} days ago"),
		},
		total: rows.iter().map(|row| row.ids.len() as u64 * 7).sum(),
		rows: shown,
		hours,
		truncated: false,
	}
}

fn snapshot() -> Snapshot {
	Snapshot {
		version: 1,
		headline: "Recording quietly · 4 sources active".into(),
		link: Link::Ready,
		daemon: Some("0.1.0".into()),
		opens_at_login: Some(false),
		sources: [
			("Apps", "Your working context, remembered"),
			("Screen", "Text captured when the screen changes"),
			("Audio", "A rolling buffer, ready when you need it"),
			("Activity", "Active time and idle periods"),
		]
		.into_iter()
		.map(|(name, detail)| {
			SourceRow {
				name: name.into(),
				running: true,
				detail: Some(detail.into()),
				settings: None,
			}
		})
		.collect(),
		moments: [
			(
				"m1",
				"A good idea, before it slips away",
				"Today, 10:42",
				"5 min",
				"What if the best memory is the one you don't have to think about keeping?",
			),
			(
				"m2",
				"The Friday plan",
				"Today, 09:15",
				"15 min",
				"Start with the smallest version. Keep the useful part, and leave room to change \
				 your mind.",
			),
			(
				"m3",
				"A walk and a thought",
				"Yesterday, 16:30",
				"5 min",
				"A little distance makes the next step easier to see.",
			),
		]
		.into_iter()
		.map(|(id, title, when, duration, snippet)| {
			Moment {
				id: id.into(),
				title: title.into(),
				when: when.into(),
				duration: duration.into(),
				snippet: Some(snippet.into()),
				playable: false,
			}
		})
		.collect(),
		owner: Some(OwnerView {
			until: "14:45".into(),
			pending: vec![PendingClient {
				id: "sample-agent".into(),
				name: "Claude Code".into(),
				kind: "agent".into(),
				agent: Some("Claude Code (Anthropic) claude-opus-5-5 on studio".into()),
				code: "DEMO-ONLY".into(),
				requested: vec!["health:summary".into(), "apps:summary".into()],
				asked: "Just now".into(),
			}],
			grants: vec![GrantRow {
				id: "sample-grant".into(),
				label: "My research assistant".into(),
				scopes: vec!["memory.profile:summary".into()],
				lookback: "7 days".into(),
				expires: Some("Tomorrow".into()),
				agent: None,
			}],
			audit: vec![
				AuditRow {
					seq: 24,
					at: "10:42".into(),
					actor: "You".into(),
					action: "moment.save".into(),
					target: "Last 5 minutes".into(),
					outcome: "allowed".into(),
					purpose: None,
				},
				AuditRow {
					seq: 23,
					at: "09:30".into(),
					actor: "My research assistant".into(),
					action: "memory.profile".into(),
					target: "Summary only".into(),
					outcome: "allowed".into(),
					purpose: Some("drafting a weekly reflection".into()),
				},
			],
			chain_ok: Some(true),
			devices: vec![],
			passphrase_session: true,
			questions: vec![QuestionRow {
				id: "ques_sample".into(),
				asker: "My research assistant".into(),
				asked: "09:30".into(),
				question: "What did I focus on this week?".into(),
				purpose: "drafting a weekly reflection".into(),
				model: Some("claude-opus-5-5".into()),
				status: "answered".into(),
				answer: Some("Mostly the budget review and two long writing sessions.".into()),
				citations: 3,
				served: "18 records · 6.2 KB".into(),
			}],
		}),
		..Snapshot::default()
	}
}

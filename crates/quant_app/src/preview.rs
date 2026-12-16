//! Synthetic, disconnected data for reviewing the real native interface.

use std::sync::Arc;

use leptoskit::prelude::GetUntracked;
use leptoskit::prelude::RwSignal;
use leptoskit::prelude::Set;
use leptoskit::prelude::Update;
use quant_model::AppChoice;
use quant_model::AuditRow;
use quant_model::CaptureChange;
use quant_model::CaptureSettings;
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

use crate::ui::CapturePanel;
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
	let capture = RwSignal::new(CapturePanel::default());
	let settings = RwSignal::new(capture_settings());
	let mut state = State::new(Arc::new(move |command| {
		if let Command::ChangeCapture(change) = &command {
			settings.update(|settings| change_settings(settings, change));
		}
		if matches!(
			command,
			Command::CaptureSettings | Command::ChangeCapture(_)
		) {
			crate::ui::finish_capture(
				capture,
				Reply {
					ok: true,
					error: None,
					data: Some(ReplyData::Capture(settings.get_untracked())),
				},
			);
			return;
		}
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
				"Preview only · connect to a live whelmo daemon to generate a pairing link.".into(),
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
					data.headline = "Recording · 4 sources".into();
				}
				Command::Lock => data.owner = None,
				Command::Unlock { .. } => data.owner.clone_from(&owner),
				Command::OpenAtLogin { enabled } => data.opens_at_login = Some(enabled),
				_ => {}
			}
			data.version += 1;
		});
		let text = match &command {
			Command::Save { minutes: 60 } => "Saved the last hour. It's in Clips.".to_owned(),
			Command::Save { minutes: 1 } => "Saved the last minute. It's in Clips.".to_owned(),
			Command::Save { minutes } => {
				format!("Saved the last {minutes} minutes. It's in Clips.")
			}
			Command::Pause {
				minutes: Some(minutes),
			} => {
				format!("Paused for {minutes} minutes. Nothing is recorded until then.")
			}
			Command::Pause { minutes: None } => "Paused until you resume.".to_owned(),
			Command::Resume => "Recording again.".to_owned(),
			Command::Lock => {
				let data = signal.get_untracked();
				if data.paused || !data.sources.iter().any(|source| source.running) {
					"Locked. Nothing is being recorded.".to_owned()
				} else {
					"Locked. whelmo is still recording.".to_owned()
				}
			}
			Command::Unlock { .. } => "Unlocked until 14:45.".to_owned(),
			_ => return,
		};
		signal.update(|data| {
			data.notice = Some(Notice { text, error: false });
		});
	}));
	state.snapshot = signal;
	state.phone = phone;
	state.history = history;
	state.capture = capture;
	state
}

/// Illustrative settings: the defaults, with Rewind and calls on.
fn capture_settings() -> CaptureSettings {
	let app = |id: &str, name: &str| {
		AppChoice {
			id: id.into(),
			name: name.into(),
		}
	};
	CaptureSettings {
		rewind: true,
		rewind_hours: 24,
		rewind_mic: true,
		rewind_system: true,
		listener: false,
		calls: true,
		keep_calls: true,
		call_browsers: true,
		screen: true,
		screen_every_secs: 10,
		screen_hours: None,
		skip_private: true,
		excluded: vec![
			app("com.1password.*", "1Password"),
			app("com.bitwarden.desktop", "Bitwarden"),
			app("com.apple.keychainaccess", "Keychain Access"),
			app("com.apple.passwords", "Passwords"),
		],
		recent: vec![
			app("com.apple.Safari", "Safari"),
			app("com.apple.Notes", "Notes"),
			app("com.tinyspeck.slackmacgap", "Slack"),
			app("com.apple.MobileSMS", "Messages"),
		],
	}
}

/// What the service would store for a change, without a daemon.
fn change_settings(settings: &mut CaptureSettings, change: &CaptureChange) {
	match change {
		CaptureChange::Rewind { on } => settings.rewind = *on,
		CaptureChange::RewindMic { on } => settings.rewind_mic = *on,
		CaptureChange::RewindSystem { on } => settings.rewind_system = *on,
		CaptureChange::Listener { on } => settings.listener = *on,
		CaptureChange::Calls { on } => settings.calls = *on,
		CaptureChange::KeepCalls { on } => settings.keep_calls = *on,
		CaptureChange::CallBrowsers { on } => settings.call_browsers = *on,
		CaptureChange::Screen { on } => settings.screen = *on,
		CaptureChange::ScreenEvery { secs } => settings.screen_every_secs = *secs,
		CaptureChange::ScreenHours { hours } => settings.screen_hours = *hours,
		CaptureChange::SkipPrivate { on } => settings.skip_private = *on,
		CaptureChange::Exclude { app } => {
			let name = settings
				.recent
				.iter()
				.find(|choice| choice.id == *app)
				.map_or_else(|| app.clone(), |choice| choice.name.clone());
			settings.recent.retain(|choice| choice.id != *app);
			settings.excluded.push(AppChoice {
				id: app.clone(),
				name,
			});
		}
		CaptureChange::Include { app } => {
			if let Some(at) = settings
				.excluded
				.iter()
				.position(|choice| choice.id == *app)
			{
				let choice = settings.excluded.remove(at);
				settings.recent.insert(0, choice);
			}
		}
	}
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
			play: None,
			badge: None,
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
	let mut call = row(
		"h2",
		HistoryKind::Call,
		"Call on FaceTime",
		"11:05",
		Some("24 min"),
		Some("…so the plan is to ship on Friday and review it together on Monday."),
		None,
		11,
	);
	call.play = Some("m1".into());
	call.badge = Some("Recorded".into());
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
		call,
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
		total: rows.iter().map(|row| row.ids.len() as u64).sum(),
		rows: shown,
		hours,
		truncated: false,
	}
}

fn snapshot() -> Snapshot {
	Snapshot {
		version: 1,
		headline: "Recording · 4 sources".into(),
		link: Link::Ready,
		daemon: Some("0.1.0".into()),
		opens_at_login: Some(false),
		sources: [
			("rewind", "The last 24 hours of sound"),
			("calls", "Notices Zoom, Meet and FaceTime calls"),
			("apps", "Which app is in front, and for how long"),
			("screen", "Text on screen, read when it changes"),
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
				"m0",
				"Call on Zoom",
				"Today, 11:30",
				"32 min",
				"So we ship the first version on Friday, and Ada takes the onboarding copy.",
			),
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
				"Start small, keep the useful part, and leave room to change your mind.",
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
				playable: true,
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
				code: "R4TX-9PLM".into(),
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
					seq: 26,
					at: "Today 11:58".into(),
					actor: "Claude Code".into(),
					action: "pair.request".into(),
					target: String::new(),
					outcome: "allowed".into(),
					purpose: None,
				},
				AuditRow {
					seq: 25,
					at: "Today 11:02".into(),
					actor: "Unknown script".into(),
					action: "memory.profile".into(),
					target: "Full profile".into(),
					outcome: "denied: no grant".into(),
					purpose: None,
				},
				AuditRow {
					seq: 24,
					at: "Today 10:42".into(),
					actor: "You".into(),
					action: "moment.save".into(),
					target: "Last 5 minutes".into(),
					outcome: "allowed".into(),
					purpose: None,
				},
				AuditRow {
					seq: 23,
					at: "Today 09:30".into(),
					actor: "My research assistant".into(),
					action: "memory.profile".into(),
					target: "Summary only".into(),
					outcome: "allowed".into(),
					purpose: Some("drafting a weekly reflection".into()),
				},
			],
			chain_ok: Some(true),
			devices: vec![quant_model::OwnerDeviceRow {
				id: "owd-studio".into(),
				label: "Studio desktop".into(),
				fingerprint: "a1b2 c3d4 e5f6 a7b8".into(),
				last_used: Some("today, 09:12".into()),
			}],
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

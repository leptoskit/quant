//! The Capture tab's settings, read from and written to the daemon's capture
//! configuration.
//!
//! The service keeps no copy: each change reads the stored settings, edits
//! one field of the JSON, and stores it again, so fields this window does not
//! show (OCR effort, image quality, whisper model) survive untouched.

use quant_api::History;
use quant_model::AppChoice;
use quant_model::CaptureChange;
use quant_model::CaptureSettings;
use quant_model::ScreenHours;
use serde_json::Value;
use serde_json::json;

/// Window titles that mark a private browsing window.
pub const PRIVATE_TITLES: [&str; 3] = ["Private Browsing", "Incognito", "InPrivate"];

/// The longest the exclusion suggestions list runs.
const RECENT: usize = 12;

/// Names for the apps Quant excludes out of the box.
const KNOWN_NAMES: [(&str, &str); 15] = [
	("com.1password.*", "1Password"),
	("com.agilebits.onepassword*", "1Password 7"),
	("com.bitwarden.desktop", "Bitwarden"),
	("org.keepassxc.keepassxc", "KeePassXC"),
	("com.keepassium.*", "KeePassium"),
	("com.hicknhacksoftware.macpass", "MacPass"),
	("com.markmcguill.strongbox*", "Strongbox"),
	("com.apple.keychainaccess", "Keychain Access"),
	("com.apple.passwords", "Passwords"),
	("com.dashlane.*", "Dashlane"),
	("com.lastpass.*", "LastPass"),
	("me.proton.pass*", "Proton Pass"),
	("in.sinew.enpass*", "Enpass"),
	("com.nordsec.nordpass*", "NordPass"),
	("com.roboform.*", "RoboForm"),
];

/// The Capture tab's view of the stored settings. `recent` is apps used
/// lately, as `(bundle id, name)`, most used first.
pub fn read(config: &Value, recent: &[(String, String)]) -> CaptureSettings {
	let flag =
		|section: &str, key: &str, default: bool| config[section][key].as_bool().unwrap_or(default);
	let strings = |section: &str, key: &str| -> Vec<String> {
		config[section][key]
			.as_array()
			.map(|items| {
				items
					.iter()
					.filter_map(Value::as_str)
					.map(str::to_owned)
					.collect()
			})
			.unwrap_or_default()
	};
	let titles = strings("screen", "excluded_title_patterns");
	let excluded_ids = strings("screen", "excluded_bundle_ids");
	let name_of = |id: &str| -> String {
		KNOWN_NAMES
			.iter()
			.find(|(known, _)| known.eq_ignore_ascii_case(id))
			.map(|(_, name)| (*name).to_owned())
			.or_else(|| {
				recent
					.iter()
					.find(|(bundle, _)| bundle.eq_ignore_ascii_case(id))
					.map(|(_, name)| name.clone())
			})
			.unwrap_or_else(|| id.to_owned())
	};
	let excluded: Vec<AppChoice> = excluded_ids
		.iter()
		.map(|id| {
			AppChoice {
				id: id.clone(),
				name: name_of(id),
			}
		})
		.collect();
	let recent = recent
		.iter()
		.filter(|(bundle, _)| !excludes(&excluded_ids, bundle))
		.take(RECENT)
		.map(|(bundle, name)| {
			AppChoice {
				id: bundle.clone(),
				name: name.clone(),
			}
		})
		.collect();
	let schedule = &config["screen"]["schedule"];
	let screen_hours = schedule.as_object().map(|_| {
		let hour = |key: &str, default: u8| {
			schedule[key]
				.as_u64()
				.and_then(|hour| u8::try_from(hour).ok())
				.unwrap_or(default)
		};
		let days: Vec<u64> = schedule["days"]
			.as_array()
			.map(|days| days.iter().filter_map(Value::as_u64).collect())
			.unwrap_or_default();
		ScreenHours {
			from: hour("from_hour", 9),
			to: hour("to_hour", 18),
			weekdays: days == [1, 2, 3, 4, 5],
		}
	});
	CaptureSettings {
		rewind: flag("rewind", "enabled", true),
		calls_only: flag("rewind", "calls_only", false),
		rewind_hours: config["rewind"]["hours"]
			.as_u64()
			.and_then(|hours| u32::try_from(hours).ok())
			.unwrap_or(24),
		rewind_mic: flag("rewind", "mic", true),
		rewind_system: flag("rewind", "system_audio", true),
		listener: flag("audio", "enabled", false),
		calls: flag("calls", "enabled", true),
		keep_calls: flag("calls", "record", true),
		call_browsers: flag("calls", "browsers", true),
		screen: flag("screen", "enabled", true),
		screen_every_secs: config["screen"]["interval_secs"].as_u64().unwrap_or(10),
		screen_hours,
		skip_private: PRIVATE_TITLES.iter().all(|private| {
			titles
				.iter()
				.any(|title| title.eq_ignore_ascii_case(private))
		}),
		excluded,
		recent,
	}
}

/// Whether an exclusion pattern list already covers `bundle`.
fn excludes(patterns: &[String], bundle: &str) -> bool {
	let bundle = bundle.to_lowercase();
	patterns.iter().any(|pattern| {
		let pattern = pattern.to_lowercase();
		match pattern.strip_suffix('*') {
			Some(prefix) => bundle.starts_with(prefix),
			None => bundle == pattern,
		}
	})
}

/// Apply one change to the stored settings' JSON.
pub fn apply(config: &mut Value, change: &CaptureChange) -> Result<(), String> {
	if !config.is_object() {
		*config = json!({});
	}
	let mut set = |section: &str, key: &str, value: Value| {
		let object = config
			.as_object_mut()
			.expect("made an object above")
			.entry(section)
			.or_insert_with(|| json!({}));
		if !object.is_object() {
			*object = json!({});
		}
		object
			.as_object_mut()
			.expect("made an object above")
			.insert(key.to_owned(), value);
	};
	match change {
		CaptureChange::CallsOnly { on } => set("rewind", "calls_only", json!(on)),
		CaptureChange::Rewind { on } => set("rewind", "enabled", json!(on)),
		CaptureChange::RewindMic { on } => set("rewind", "mic", json!(on)),
		CaptureChange::RewindSystem { on } => set("rewind", "system_audio", json!(on)),
		CaptureChange::Listener { on } => set("audio", "enabled", json!(on)),
		CaptureChange::Calls { on } => set("calls", "enabled", json!(on)),
		CaptureChange::KeepCalls { on } => set("calls", "record", json!(on)),
		CaptureChange::CallBrowsers { on } => set("calls", "browsers", json!(on)),
		CaptureChange::Screen { on } => set("screen", "enabled", json!(on)),
		CaptureChange::ScreenEvery { secs } => {
			set("screen", "interval_secs", json!((*secs).clamp(2, 3600)));
		}
		CaptureChange::ScreenHours { hours } => {
			let schedule = hours.map(|hours| {
				let days: Vec<u8> = if hours.weekdays {
					vec![1, 2, 3, 4, 5]
				} else {
					Vec::new()
				};
				json!({
					"from_hour": hours.from.min(23),
					"to_hour": hours.to.clamp(1, 24),
					"days": days,
				})
			});
			set("screen", "schedule", schedule.unwrap_or(Value::Null));
		}
		CaptureChange::SkipPrivate { on } => {
			let mut titles = list(config, "excluded_title_patterns");
			titles.retain(|title| {
				!PRIVATE_TITLES
					.iter()
					.any(|private| title.eq_ignore_ascii_case(private))
			});
			if *on {
				titles.extend(PRIVATE_TITLES.iter().map(|title| (*title).to_owned()));
			}
			config["screen"]["excluded_title_patterns"] = json!(titles);
		}
		CaptureChange::Exclude { app } => {
			let app = app.trim();
			if app.is_empty() || app == "*" || app.contains(char::is_whitespace) {
				return Err("Enter an app's bundle id, like com.apple.Notes".to_owned());
			}
			let mut ids = list(config, "excluded_bundle_ids");
			if !excludes(&ids, app) {
				ids.push(app.to_owned());
			}
			config["screen"]["excluded_bundle_ids"] = json!(ids);
		}
		CaptureChange::Include { app } => {
			let mut ids = list(config, "excluded_bundle_ids");
			ids.retain(|id| !id.eq_ignore_ascii_case(app));
			config["screen"]["excluded_bundle_ids"] = json!(ids);
		}
	}
	Ok(())
}

/// A string list under `screen`, made present.
fn list(config: &mut Value, key: &str) -> Vec<String> {
	if !config["screen"].is_object() {
		config["screen"] = json!({});
	}
	config["screen"][key]
		.as_array()
		.map(|items| {
			items
				.iter()
				.filter_map(Value::as_str)
				.map(str::to_owned)
				.collect()
		})
		.unwrap_or_default()
}

/// Apps in front lately, most time first, as `(bundle id, name)`. Quant
/// itself is left out.
pub fn recent_apps(page: &History) -> Vec<(String, String)> {
	let mut totals: Vec<(String, String, i64)> = Vec::new();
	for record in &page.records {
		let bundle = record.data.get("bundle_id").and_then(Value::as_str);
		let name = record.data.get("app").and_then(Value::as_str);
		let (Some(bundle), Some(name)) = (bundle, name) else {
			continue;
		};
		if bundle.eq_ignore_ascii_case("dev.leptoskit.quant") {
			continue;
		}
		let seconds = record
			.end
			.map_or(0, |end| end.duration_since(record.start).as_secs())
			.max(1);
		match totals
			.iter_mut()
			.find(|(known, ..)| known.eq_ignore_ascii_case(bundle))
		{
			Some(entry) => entry.2 += seconds,
			None => totals.push((bundle.to_owned(), name.to_owned(), seconds)),
		}
	}
	totals.sort_by_key(|(.., seconds)| std::cmp::Reverse(*seconds));
	totals
		.into_iter()
		.map(|(bundle, name, _)| (bundle, name))
		.collect()
}

#[cfg(test)]
mod tests {
	use super::*;

	/// The daemon's defaults, as `quant capture show` prints them.
	fn defaults() -> Value {
		json!({
			"screen": {
				"enabled": true,
				"interval_secs": 10,
				"ocr_level": "fast",
				"excluded_bundle_ids": ["com.1password.*", "com.apple.keychainaccess"],
				"excluded_title_patterns": ["Private Browsing", "Incognito", "InPrivate"],
				"schedule": null
			},
			"audio": { "enabled": false, "whisper_model": "/models/base.bin" },
			"rewind": { "enabled": true, "hours": 24, "mic": true, "system_audio": true },
			"calls": { "enabled": true, "record": true, "browsers": true }
		})
	}

	fn recent() -> Vec<(String, String)> {
		vec![
			("com.apple.Safari".into(), "Safari".into()),
			("com.1password.1password".into(), "1Password".into()),
			("com.apple.Notes".into(), "Notes".into()),
		]
	}

	#[test]
	fn reads_the_defaults_in_plain_words() {
		let settings = read(&defaults(), &recent());
		assert!(settings.rewind && settings.rewind_mic && settings.rewind_system);
		assert!(!settings.listener);
		assert!(!settings.calls_only);
		assert!(settings.calls && settings.keep_calls && settings.call_browsers);
		assert!(settings.screen && settings.skip_private);
		assert_eq!(settings.screen_every_secs, 10);
		assert_eq!(settings.screen_hours, None);
		assert_eq!(settings.excluded[0].name, "1Password");
		assert_eq!(settings.excluded[1].name, "Keychain Access");
		// 1Password is already excluded, so it is not offered again.
		let offered: Vec<_> = settings
			.recent
			.iter()
			.map(|app| app.name.as_str())
			.collect();
		assert_eq!(offered, ["Safari", "Notes"]);
	}

	#[test]
	fn changes_touch_one_field_and_keep_the_rest() {
		let mut config = defaults();
		apply(&mut config, &CaptureChange::Listener { on: true }).unwrap();
		apply(&mut config, &CaptureChange::CallsOnly { on: true }).unwrap();
		assert!(read(&config, &[]).calls_only);
		apply(&mut config, &CaptureChange::KeepCalls { on: false }).unwrap();
		apply(&mut config, &CaptureChange::ScreenEvery { secs: 0 }).unwrap();
		apply(
			&mut config,
			&CaptureChange::ScreenHours {
				hours: Some(ScreenHours::default()),
			},
		)
		.unwrap();
		apply(
			&mut config,
			&CaptureChange::Exclude {
				app: " com.apple.Notes ".into(),
			},
		)
		.unwrap();
		apply(
			&mut config,
			&CaptureChange::Exclude {
				app: "com.1password.1password".into(),
			},
		)
		.unwrap();
		apply(
			&mut config,
			&CaptureChange::Include {
				app: "com.apple.keychainaccess".into(),
			},
		)
		.unwrap();
		assert_eq!(config["audio"]["whisper_model"], "/models/base.bin");
		assert_eq!(config["screen"]["ocr_level"], "fast");
		let settings = read(&config, &recent());
		assert!(settings.listener && !settings.keep_calls);
		assert_eq!(settings.screen_every_secs, 2);
		assert_eq!(settings.screen_hours, Some(ScreenHours::default()));
		assert_eq!(config["screen"]["schedule"]["days"], json!([1, 2, 3, 4, 5]));
		let excluded: Vec<_> = settings
			.excluded
			.iter()
			.map(|app| app.id.as_str())
			.collect();
		// The 1Password pattern already covered its app.
		assert_eq!(excluded, ["com.1password.*", "com.apple.Notes"]);
		assert_eq!(settings.excluded[1].name, "Notes");

		apply(&mut config, &CaptureChange::ScreenHours { hours: None }).unwrap();
		assert!(config["screen"]["schedule"].is_null());
		assert!(
			apply(
				&mut config,
				&CaptureChange::Exclude {
					app: "two words".into()
				}
			)
			.is_err()
		);
	}

	#[test]
	fn private_windows_toggle_without_losing_other_titles() {
		let mut config = defaults();
		config["screen"]["excluded_title_patterns"] =
			json!(["Private Browsing", "Incognito", "InPrivate", "Payroll"]);
		apply(&mut config, &CaptureChange::SkipPrivate { on: false }).unwrap();
		assert_eq!(
			config["screen"]["excluded_title_patterns"],
			json!(["Payroll"])
		);
		assert!(!read(&config, &[]).skip_private);
		apply(&mut config, &CaptureChange::SkipPrivate { on: true }).unwrap();
		assert!(read(&config, &[]).skip_private);
		assert_eq!(
			config["screen"]["excluded_title_patterns"][0],
			json!("Payroll")
		);
	}

	#[test]
	fn an_empty_config_reads_as_the_defaults() {
		let settings = read(&json!({}), &[]);
		assert!(settings.rewind && settings.calls && settings.keep_calls && settings.screen);
		assert!(!settings.listener);
		let mut config = json!(null);
		apply(&mut config, &CaptureChange::Calls { on: false }).unwrap();
		assert_eq!(config["calls"]["enabled"], false);
	}
}

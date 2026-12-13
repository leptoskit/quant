use quant_model::phone::Link;
use quant_model::phone::Snapshot;
use quant_model::phone::Storage;

use crate::phone::Grant;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Reading {
	bpm: u16,
	time_ms: i64,
}

#[derive(Default)]
struct Projection {
	hidden_through: Option<i64>,
	last_visible: Option<i64>,
}

impl Projection {
	fn update(&mut self, snapshot: &Snapshot, permission: Grant) -> Option<Reading> {
		if permission != Grant::Granted
			|| snapshot.storage != Storage::Open
			|| snapshot.link != Link::Ready
			|| !snapshot.collecting
		{
			// Re-enabling the surface must not revive a sample that was already
			// hidden.
			self.hidden_through = self
				.hidden_through
				.max(self.last_visible.take())
				.max(snapshot.latest_heart_rate_time_ms);
			return None;
		}

		let time_ms = snapshot.latest_heart_rate_time_ms?;
		let bpm = snapshot.latest_heart_rate_bpm?;
		if self.hidden_through.is_some_and(|hidden| time_ms <= hidden) {
			return None;
		}
		self.last_visible = Some(time_ms);
		Some(Reading { bpm, time_ms })
	}
}

#[cfg(all(target_arch = "wasm32", feature = "watchos"))]
mod guest {
	use std::borrow::Cow;
	use std::cell::RefCell;

	use leptoskit::guest::spawn;
	use leptoskit::prelude::GetUntracked;
	use leptoskit::prelude::WithUntracked;
	use leptoskit_bridge::MethodId;
	use leptoskit_bridge::guest::Client;

	use super::Projection;
	use super::Reading;
	use crate::phone::State;

	const PLUGIN: &str = "quant-watch-complication";

	#[derive(Default)]
	struct Publisher {
		projection: Projection,
		desired: Option<Reading>,
		#[allow(clippy::option_option)]
		published: Option<Option<Reading>>,
		publishing: bool,
		service_failed: bool,
	}

	thread_local! {
		static PUBLISHER: RefCell<Publisher> = RefCell::default();
	}

	pub(crate) fn update(state: &State) {
		let permission = state.permissions.get_untracked().wearable;
		PUBLISHER.with_borrow_mut(|publisher| {
			if !publisher.service_failed {
				publisher.desired = state
					.snapshot
					.with_untracked(|snapshot| publisher.projection.update(snapshot, permission));
			}
		});
		schedule();
	}

	pub(crate) fn service_failed() {
		PUBLISHER.with_borrow_mut(|publisher| {
			publisher.service_failed = true;
			publisher.desired = None;
		});
		schedule();
	}

	fn schedule() {
		let start = PUBLISHER.with_borrow_mut(|publisher| {
			if publisher.publishing || publisher.published == Some(publisher.desired) {
				return false;
			}
			publisher.publishing = true;
			true
		});
		if start {
			spawn(publish());
		}
	}

	async fn publish() {
		// Keep one call in flight so a late write cannot race a clear. Coalesce
		// service or permission changes while the host applies the last one.
		while let Some(next) = PUBLISHER.with_borrow(|publisher| {
			(publisher.published != Some(publisher.desired)).then_some(publisher.desired)
		}) {
			let payload: Cow<'static, str> = match next {
				Some(reading) => {
					Cow::Owned(format!(
						"{{\"bpm\":{},\"measuredAtMs\":{}}}",
						reading.bpm, reading.time_ms
					))
				}
				None => Cow::Borrowed("null"),
			};
			let call =
				Client::new(PLUGIN).and_then(|client| client.call(MethodId(1), payload.as_bytes()));
			let Ok(call) = call else { break };
			if call.await.is_err() {
				if PUBLISHER.with_borrow(|publisher| publisher.desired == next) {
					break;
				}
				continue;
			}
			PUBLISHER.with_borrow_mut(|publisher| publisher.published = Some(next));
		}
		PUBLISHER.with_borrow_mut(|publisher| publisher.publishing = false);
	}
}

#[cfg(all(target_arch = "wasm32", feature = "watchos"))]
pub(crate) use guest::service_failed;
#[cfg(all(target_arch = "wasm32", feature = "watchos"))]
pub(crate) use guest::update;

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn paired_recording_with_permission_publishes_only_a_new_local_reading() {
		let mut projection = Projection::default();
		let mut snapshot = Snapshot {
			link: Link::Ready,
			storage: Storage::Open,
			collecting: true,
			latest_heart_rate_bpm: Some(72),
			latest_heart_rate_time_ms: Some(100),
			..Snapshot::default()
		};
		assert_eq!(projection.update(&snapshot, Grant::Unknown), None);
		assert_eq!(projection.update(&snapshot, Grant::Granted), None);

		snapshot.latest_heart_rate_time_ms = Some(101);
		let reading = Some(Reading {
			bpm: 72,
			time_ms: 101,
		});
		assert_eq!(projection.update(&snapshot, Grant::Granted), reading);

		snapshot.collecting = false;
		snapshot.latest_heart_rate_time_ms = None;
		assert_eq!(projection.update(&snapshot, Grant::Granted), None);
		snapshot.collecting = true;
		snapshot.latest_heart_rate_time_ms = Some(101);
		assert_eq!(projection.update(&snapshot, Grant::Granted), None);

		snapshot.latest_heart_rate_time_ms = Some(102);
		assert!(projection.update(&snapshot, Grant::Granted).is_some());
		snapshot.link = Link::Pending {
			code: "ABC123".into(),
		};
		assert_eq!(projection.update(&snapshot, Grant::Granted), None);
		snapshot.link = Link::Unpaired;
		assert_eq!(projection.update(&snapshot, Grant::Granted), None);
		snapshot.link = Link::Revoked;
		assert_eq!(projection.update(&snapshot, Grant::Granted), None);
		snapshot.link = Link::Ready;
		assert_eq!(projection.update(&snapshot, Grant::Granted), None);
	}
}

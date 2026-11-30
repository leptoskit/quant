use std::task::Context;
use std::task::Waker;

use leptoskit_bridge::Bytes;
use leptoskit_bridge::CallId;
use leptoskit_bridge::MethodId;
use leptoskit_bridge::PluginId;
use leptoskit_bridge_ffi::app::AppService;
use leptoskit_native::HeadlessBackend;
use leptoskit_native::NativeEvent;
use leptoskit_wasm::WasmHost;
use serde_json::Value;
use serde_json::json;

use super::*;

#[tokio::test]
#[ignore = "requires the compiled watchOS guest at QUANT_WATCH_TEST_WASM"]
async fn watch_guest_publishes_a_live_sample_and_clears_on_pause() {
	let wasm = std::fs::read(std::env::var_os("QUANT_WATCH_TEST_WASM").unwrap()).unwrap();
	let daemon = daemon().await;
	let mut worker = WorkerHarness::start("Synthetic watch", true);
	assert!(
		worker
			.send(Job::Command(Command::Pair {
				link: daemon.link.clone()
			}))
			.await
			.ok
	);
	let Link::Pending { code } = worker.snapshot().link else {
		panic!("expected pending pairing");
	};
	daemon.approve_with(&code, &WATCH_SCOPES).await;
	assert!(worker.send(Job::Command(Command::Upload)).await.ok);
	assert_eq!(worker.snapshot().link, Link::Ready);
	worker.stop();

	let data = worker._dir.path().join("data");
	let mut guest = Guest::open(&wasm, &data);
	guest.until(|g| g.reading.is_some()).await;
	guest.sample(71);
	guest
		.until(|g| g.reading.is_some() && g.watch_text("71 bpm", None))
		.await;
	assert_eq!(guest.publications, [Value::Null]);

	assert!(guest.watch_text("Allow sensors", Some(NativeEvent::Press)));
	guest.until(|g| g.watch_text("Sensors OK", None)).await;
	assert_eq!(guest.publications, [Value::Null]);
	let measured_at_ms = guest.sample(74);
	guest.until(|g| g.publications.len() == 2).await;
	assert_eq!(
		guest.publications[1],
		json!({ "bpm": 74, "measuredAtMs": measured_at_ms }),
	);

	assert!(guest.watch_text("Pause", Some(NativeEvent::Press)));
	guest.until(|g| g.publications.len() == 3).await;
	assert_eq!(guest.publications[2], Value::Null);
	guest.service.close().await.unwrap();
}

struct Guest {
	host: WasmHost<HeadlessBackend>,
	service: Box<dyn AppService>,
	complication: PluginId,
	secure_store: PluginId,
	reading: Option<CallId>,
	publications: Vec<Value>,
}

impl Guest {
	fn open(wasm: &[u8], data: &std::path::Path) -> Self {
		let mut host = WasmHost::headless(wasm).unwrap();
		let service = quant_phone::from_app_dirs(data, data).unwrap()(&mut host).unwrap();
		let bridge = host.plugins();
		let mut plugin = |name: &str, methods: &[MethodId]| {
			let id = bridge.register(name, methods.iter().copied()).unwrap();
			for method in methods {
				bridge.grant(id, *method, true).unwrap();
			}
			id
		};
		let complication = plugin("quant-watch-complication", &[MethodId(1)]);
		let secure_store = plugin("secure-store", &[MethodId(0), MethodId(1)]);
		plugin(wearable::NAME, wearable::METHODS);
		host.enable_timers().unwrap();
		host.start(190.0, 220.0).unwrap();
		Self {
			host,
			service,
			complication,
			secure_store,
			reading: None,
			publications: Vec::new(),
		}
	}

	async fn until(&mut self, reached: impl Fn(&mut Self) -> bool) {
		tokio::time::timeout(Duration::from_secs(10), async {
			while !reached(self) {
				self.pump();
				tokio::time::sleep(Duration::from_millis(5)).await;
			}
		})
		.await
		.expect("watch guest did not reach the expected state");
	}

	fn pump(&mut self) {
		let work = self
			.service
			.poll(&mut self.host, &mut Context::from_waker(Waker::noop()))
			.unwrap();
		for call in work.cancelled {
			self.host.cancel_timer(call);
			if self.reading == Some(call) {
				self.reading = None;
			}
		}
		for request in work.requests {
			if self.host.serve(&request) {
				continue;
			}
			let reply = if request.plugin == self.complication {
				self.publications
					.push(serde_json::from_slice(&request.payload).unwrap());
				Bytes::new()
			} else if request.plugin == self.secure_store {
				match request.method.0 {
					0 => Bytes::from_static(&[0; 4]),
					1 => Bytes::new(),
					_ => unreachable!(),
				}
			} else {
				match request.method {
					wearable::CAPABILITIES => {
						Bytes::from(
							wearable::Capabilities {
								platform: wearable::PlatformKind::WatchOs,
								sensors: wearable::SensorMask::HEART_RATE,
								passive_monitoring: true,
								live_sessions: false,
								samsung_sensor_sdk: false,
								huawei_sensor_kit: false,
								off_body_detection: false,
							}
							.encode(),
						)
					}
					wearable::PERMISSION | wearable::REQUEST_PERMISSION => {
						// HealthKit continues to hide read grants after asking.
						Bytes::from_static(&[0; 4])
					}
					wearable::START_PASSIVE | wearable::STOP_PASSIVE => Bytes::new(),
					wearable::NEXT_BATCH => {
						assert!(self.reading.replace(request.id).is_none());
						continue;
					}
					_ => unreachable!(),
				}
			};
			self.host.plugins().complete(request.id, Ok(reply)).unwrap();
		}
		self.host.poll_due_timers().unwrap();
		self.host.wake_plugins().unwrap();
	}

	fn sample(&mut self, bpm: u16) -> i64 {
		let time_ms = Timestamp::now().as_millisecond();
		let reading = wearable::Batch {
			dropped: 0,
			readings: vec![wearable::Reading::HeartRate {
				time_ms,
				bpm: f64::from(bpm),
				accuracy: wearable::Accuracy::High,
			}],
		}
		.encode()
		.unwrap();
		let id = self.reading.take().unwrap();
		self.host
			.plugins()
			.complete(id, Ok(reading.into()))
			.unwrap();
		self.host.wake_plugins().unwrap();
		time_ms
	}

	fn watch_text(&mut self, label: &str, event: Option<NativeEvent>) -> bool {
		let surface = self.host.surface();
		let mut pending: Vec<_> = surface.root().into_iter().collect();
		while let Some(node) = pending.pop() {
			if surface.props(node).text.as_deref() == Some(label) {
				if let Some(event) = event {
					self.host.dispatch(node, &event).unwrap();
				}
				return true;
			}
			pending.extend_from_slice(surface.children(node));
		}
		false
	}
}

//! The `calls` source on Linux: a `comms.call` record for each call,
//! noticed from which apps are recording through the sound server.
//!
//! It reads only the server's list of recording streams, never audio; the
//! daemon keeps the call's stretch of the rolling buffer once it ends.

use super::Context;
use super::pulse;
use crate::config::CallsConfig;

/// Check for calls until stopped.
pub(crate) fn run(cx: &Context, config: &CallsConfig, gated: Option<&crate::RewindConfig>) {
	crate::call_capture::run(cx, config, gated, pulse::recording_apps);
}

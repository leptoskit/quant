//! Platform host registration generated from this runner's dependencies.
#[cfg(target_os = "macos")]
include!(concat!(
	env!("CARGO_MANIFEST_DIR"),
	"/../../.leptoskit/macos/registrant.rs"
));

// The shared Swift host links these hooks in both targets. Only the production
// registrant links quant_service, which supplies the real hooks.
#[cfg(all(target_os = "macos", quant_ui_preview))]
mod preview {
	#[unsafe(no_mangle)]
	extern "C" fn quant_desktop_start(_cache: *const std::ffi::c_char) -> i32 {
		-1
	}

	#[unsafe(no_mangle)]
	extern "C" fn quant_desktop_stop() {}
}

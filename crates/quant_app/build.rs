//! Platform cfgs for the guest build.

fn main() -> Result<(), leptoskit_build::Error> {
	// `companion_ui`: the phone screen with its Vault and Ask companions.
	// Native builds (tests) always have it; Wasm guests only with the
	// `companion` feature, which watches leave off.
	println!("cargo::rustc-check-cfg=cfg(companion_ui)");
	let wasm = std::env::var("CARGO_CFG_TARGET_ARCH").is_ok_and(|arch| arch == "wasm32");
	if !wasm || std::env::var_os("CARGO_FEATURE_COMPANION").is_some() {
		println!("cargo::rustc-cfg=companion_ui");
	}
	leptoskit_build::platforms()
}

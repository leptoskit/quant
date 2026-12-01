fn main() {
	println!("cargo::rerun-if-env-changed=LEPTOSKIT_APP_TARGET");
	println!("cargo::rustc-check-cfg=cfg(quant_ui_preview)");
	if std::env::var("LEPTOSKIT_APP_TARGET").as_deref() == Ok("desktop-preview") {
		println!("cargo::rustc-cfg=quant_ui_preview");
	}
}

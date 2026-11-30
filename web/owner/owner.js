const boot = document.querySelector("#leptoskit-splash");

try {
  const { default: init } = await import("/pkg/quant_app.js");
  await init({ module_or_path: "/pkg/quant_app_bg.wasm" });
  boot.remove();
} catch {
  boot.textContent = "Quant could not start. Reload this page to try again.";
}

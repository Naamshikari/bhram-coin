fn main() {
    // `cargo test` in a fresh copy: the window is built by `npm run build`,
    // which packaging/build.ts always runs. Without it the app says so.
    let window = std::path::Path::new("../dist");
    if !window.exists() {
        let page = "<!doctype html><title>BHRAM</title><p>The window is missing from this build. Run: npm run build";
        if let Err(e) = std::fs::create_dir_all(window).and_then(|()| std::fs::write(window.join("index.html"), page)) {
            println!("cargo::warning=no window: {e}");
        }
    }
    // The window and the app are built by two programs. Both must agree on
    // whether the balance swap is in; its command is named in the window.
    let script = window.join("app.js");
    println!("cargo::rerun-if-changed={}", script.display());
    let shown = std::fs::read_to_string(&script).ok().map(|s| s.contains("swap_list"));
    let on = std::env::var_os("CARGO_FEATURE_SWAP").is_some();
    assert!(shown.is_none_or(|s| s == on), "the window was built with the swap {}, the app with it {}; run `npm run build` with BHRAM_SWAP={}",
        if on { "off" } else { "on" }, if on { "on" } else { "off" }, u8::from(on));
    tauri_build::build();
}

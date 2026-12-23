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
    tauri_build::build();
}

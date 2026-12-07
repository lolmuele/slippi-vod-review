use tauri::{WebviewUrl, WebviewWindowBuilder};

fn main() {
    tauri::Builder::default()
        .setup(|app| {
            let engine = std::env::var("TEST_ENGINE").unwrap_or_else(|_| "tauri".into());
            let media = std::env::var("TEST_MEDIA").unwrap_or_default();
            let url = format!("index.html?engine={engine}&mediadir={media}");
            WebviewWindowBuilder::new(app, "main", WebviewUrl::App(url.into()))
                .title("tauri webview test")
                .inner_size(1700.0, 760.0)
                .build()?;
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

#[allow(dead_code)]
mod provenance {
    include!("build-provenance.rs");
}

use std::{env, fs, path::Path};

fn mime_for(path: &Path) -> &'static str {
    // Vite also emits the fonts and images the page references; an image served
    // as octet-stream is not reliably decoded (SVG never is).
    match path.extension().and_then(|s| s.to_str()) {
        Some("html") => "text/html; charset=utf-8",
        Some("js") => "text/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("woff2") => "font/woff2",
        Some("png") => "image/png",
        Some("svg") => "image/svg+xml",
        Some("json" | "map") => "application/json",
        _ => "application/octet-stream",
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let repo = manifest.join("../..");
    let source = provenance::verified_source(&repo).unwrap_or_default();
    println!("cargo:rustc-env=OVERLORD_SOURCE_HASH={source}");
    provenance::emit_watched(&repo);
    provenance::emit_dashboard(&repo);
    let root = Path::new("web/dist");
    if !root.join("index.html").exists() {
        return Err("Build the UI first: cargo xtask overlord-web at the repository root".into());
    }
    let mut code = String::from("const WEB_ASSETS: &[(&str, &[u8], &str)] = &[\n");
    for relative in provenance::asset_paths(&repo).ok_or("Missing dashboard asset list")? {
        let path = root.join(&relative);
        let route = match relative.as_str() {
            "index.html" => "/".into(),
            "design.html" => "/design".into(),
            _ => format!("/{relative}"),
        };
        let mime = mime_for(&path);
        code.push_str(&format!(
            "({route:?}, include_bytes!({:?}), {mime:?}),\n",
            fs::canonicalize(path)?
        ));
    }
    code.push_str("];\n");
    fs::write(Path::new(&env::var("OUT_DIR")?).join("web_assets.rs"), code)?;
    Ok(())
}

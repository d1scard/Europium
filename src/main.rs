//! Europium: a fast, native, local-first Markdown knowledge base.
//!
//! Usage: `europium [VAULT_DIR | FILE | obsidian://URI]`

// No console window on Windows.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod ui;

use std::path::{Path, PathBuf};
use ui::Startup;

/// Find the vault for a file: the nearest ancestor with a `.obsidian`
/// folder, or the file's own folder.
fn vault_for(file: &Path) -> PathBuf {
    let start = file.parent().unwrap_or(Path::new("."));
    let mut d = Some(start);
    while let Some(dir) = d {
        if dir.join(".obsidian").is_dir() {
            return dir.to_path_buf();
        }
        d = dir.parent();
    }
    start.to_path_buf()
}

fn parse_args() -> Result<Startup, String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "-h" || a == "--help") {
        println!("Usage: europium [VAULT_DIR | FILE | obsidian://URI]");
        std::process::exit(0);
    }
    if args.iter().any(|a| a == "-V" || a == "--version") {
        println!("europium {}", env!("CARGO_PKG_VERSION"));
        std::process::exit(0);
    }
    let Some(arg) = args.into_iter().rfind(|a| !a.starts_with("--")) else {
        return Ok(Startup::None);
    };
    if arg.starts_with(europium::uri::SCHEME) {
        return europium::uri::parse(&arg).map(Startup::Uri).ok_or_else(|| format!("Invalid URI: {arg}"));
    }
    let p = europium::paths::canonicalize(&arg).map_err(|e| format!("{arg}: {e}"))?;
    if p.is_dir() { Ok(Startup::Vault(p)) } else { Ok(Startup::File(vault_for(&p), p)) }
}

fn main() -> eframe::Result<()> {
    let startup = match parse_args() {
        Ok(s) => s,
        Err(e) => {
            eprintln!("europium: {e}");
            std::process::exit(2);
        }
    };
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Europium")
            .with_app_id("europium")
            .with_inner_size([1280.0, 800.0])
            .with_min_inner_size([640.0, 400.0])
            .with_icon(eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon.png")).unwrap_or_default()),
        ..Default::default()
    };
    eframe::run_native(
        "Europium",
        options,
        Box::new(move |cc| {
            cc.egui_ctx.set_fonts(ui::theme::fonts("", "", ""));
            Ok(Box::new(ui::EuropiumApp::new(cc, startup)))
        }),
    )
}

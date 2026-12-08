//! inkrun: a fast, self-hosted newspaper blog that runs on Termux.

mod app;
mod auth;
mod db;
mod http;
mod md;
mod util;
mod views;

use std::path::PathBuf;

use app::{App, Config};
use db::Db;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--version" || a == "-V") {
        println!("inkrun {}", env!("CARGO_PKG_VERSION"));
        return;
    }
    if args.iter().any(|a| a == "--help" || a == "-h") {
        print_help();
        return;
    }
    if let Err(e) = run() {
        eprintln!("inkrun: {e}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let data_dir = std::env::var("INKRUN_DATA_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("data"));
    let addr = std::env::var("INKRUN_ADDR").unwrap_or_else(|_| "127.0.0.1:8080".to_string());
    let site_name = std::env::var("INKRUN_SITE_NAME").unwrap_or_else(|_| "inkrun".to_string());
    let tagline = std::env::var("INKRUN_TAGLINE")
        .unwrap_or_else(|_| "A one-person paper, set from a phone.".to_string());
    let secure_cookies = std::env::var("INKRUN_SECURE_COOKIES")
        .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
        .unwrap_or(false);
    let admin_password = std::env::var("INKRUN_ADMIN_PASSWORD").ok();
    let base_url = std::env::var("INKRUN_BASE_URL")
        .ok()
        .map(|s| s.trim().trim_end_matches('/').to_string())
        .filter(|s| !s.is_empty());

    let trust_proxy = std::env::var("INKRUN_TRUST_PROXY")
        .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
        .unwrap_or(false);

    std::fs::create_dir_all(&data_dir)?;
    let db = Db::open(&data_dir.join("inkrun.db"))?;
    let config = Config {
        data_dir: data_dir.clone(),
        site_name,
        tagline,
        secure_cookies,
        admin_password,
        base_url,
        trust_proxy,
    };
    let app = App::new(db, config);
    app.bootstrap_admin();

    println!(
        "inkrun {} listening on http://{addr}",
        env!("CARGO_PKG_VERSION")
    );
    println!("data: {}", data_dir.display());
    if addr.starts_with("127.0.0.1") || addr.starts_with("localhost") {
        println!("bind to 0.0.0.0 (INKRUN_ADDR) or use a tunnel to reach it from another device");
    }
    http::serve(&addr, move |req| app.handle(req))?;
    Ok(())
}

fn print_help() {
    println!(
        "inkrun {} - a fast, self-hosted newspaper blog\n\n\
         Usage: inkrun\n\n\
         Environment:\n\
         \x20 INKRUN_ADDR            address to listen on (default 127.0.0.1:8080)\n\
         \x20 INKRUN_DATA_DIR        where the database and media live (default ./data)\n\
         \x20 INKRUN_SITE_NAME       the paper's name (default inkrun)\n\
         \x20 INKRUN_TAGLINE         the line under the nameplate\n\
         \x20 INKRUN_ADMIN_PASSWORD  the first desk password (generated if unset)\n\
         \x20 INKRUN_SECURE_COOKIES  set to 1 when served over HTTPS\n\
         \x20 INKRUN_BASE_URL       the public address, for correct feed links\n\
         \x20 INKRUN_TRUST_PROXY    set to 1 behind a reverse proxy or tunnel\n\n\
         The desk lives at /admin; the paper at /. Data stays in one SQLite file.",
        env!("CARGO_PKG_VERSION")
    );
}

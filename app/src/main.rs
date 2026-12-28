// SPDX-License-Identifier: AGPL-3.0-or-later
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
use std::time::Duration;

fn usage() -> ! {
    eprintln!(
        "Raccoon {} - an independent web browser (AGPL-3.0-or-later)\n\n\
         Usage:\n  raccoon [--profile NAME | --private] [URL]\n  raccoon --screenshot OUT.png [--width W] [--height H] URL\n  raccoon --pdf OUT.pdf URL\n\n\
         --profile NAME  unlock (or create) this encrypted profile\n\
         --private       use no profile: nothing is written to disk\n",
        env!("CARGO_PKG_VERSION")
    );
    std::process::exit(2);
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut shot: Option<String> = None;
    let mut pdf: Option<String> = None;
    let mut width = 1280u32;
    let mut height: Option<u32> = None;
    let mut url: Option<String> = None;
    let mut opts = raccoon_app::StartOptions::default();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--screenshot" => { i += 1; shot = Some(args.get(i).cloned().unwrap_or_else(|| usage())); }
            "--pdf" => { i += 1; pdf = Some(args.get(i).cloned().unwrap_or_else(|| usage())); }
            "--width" => { i += 1; width = args.get(i).and_then(|v| v.parse().ok()).unwrap_or_else(|| usage()); }
            "--height" => { i += 1; height = Some(args.get(i).and_then(|v| v.parse().ok()).unwrap_or_else(|| usage())); }
            "--profile" => { i += 1; opts.profile = Some(args.get(i).cloned().unwrap_or_else(|| usage())); }
            "--private" => opts.private = true,
            "-h" | "--help" => usage(),
            a => url = Some(a.to_owned()),
        }
        i += 1;
    }
    let url = raccoon_net::fixup_input(url.as_deref().unwrap_or("about:home"));
    if let Some(out) = shot.as_ref().or(pdf.as_ref()) {
        let opts = raccoon_app::headless::Options { width, height, timeout: Duration::from_secs(std::env::var("RACCOON_TIMEOUT_S").ok().and_then(|v| v.parse().ok()).unwrap_or(30)) };
        let make = if shot.is_some() { raccoon_app::headless::screenshot } else { raccoon_app::headless::pdf };
        if let Err(e) = make(&url, std::path::Path::new(out), &opts) {
            eprintln!("raccoon: {e}");
            std::process::exit(1);
        }
        return;
    }
    if let Err(e) = raccoon_app::run(url, opts) {
        eprintln!("raccoon: {e}");
        std::process::exit(1);
    }
}

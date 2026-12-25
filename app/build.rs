// SPDX-License-Identifier: AGPL-3.0-or-later
//! Puts the icon into the Windows executable.

use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    let ico = Path::new(&std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("../assets/raccoon.ico");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed={}", ico.display());
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let rc = out.join("raccoon.rc");
    std::fs::write(&rc, format!("1 ICON \"{}\"\n", ico.display().to_string().replace('\\', "/"))).unwrap();
    let ran = |c: &mut Command| c.output().map_or(false, |o| o.status.success());
    let arch = std::env::var("CARGO_CFG_TARGET_ARCH").unwrap();
    let format = match arch.as_str() {
        "x86_64" => Some("pe-x86-64"),
        "x86" => Some("pe-i386"),
        _ => None,
    };
    let obj = out.join("icon.o");
    if let Some(format) = format {
        for tool in [format!("{}-w64-mingw32-windres", if arch == "x86" { "i686" } else { "x86_64" }), "x86_64-w64-mingw32-windres".into(), "windres".into()] {
            if ran(Command::new(tool).arg("-F").arg(format).arg("-i").arg(&rc).arg("-o").arg(&obj)) {
                println!("cargo:rustc-link-arg-bins={}", obj.display());
                return;
            }
        }
    }
    let res = out.join("icon.res");
    if ran(Command::new("zig").arg("rc").arg("--").arg(&rc).arg(&res)) {
        println!("cargo:rustc-link-arg-bins={}", res.display());
        return;
    }
    println!("cargo:warning=no resource compiler (windres or zig): raccoon.exe has no icon");
}

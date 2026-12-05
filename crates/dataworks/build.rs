// SPDX-License-Identifier: Apache-2.0
//! Embeds the app icon into the Windows executable.
#![forbid(unsafe_code)]
#![allow(clippy::print_stdout, reason = "build scripts talk to cargo on stdout")]

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-changed=windows/dataworks.rc");
    println!("cargo::rerun-if-changed=../../assets/icons/dataworks.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let embedded = embed_resource::compile("windows/dataworks.rc", embed_resource::NONE)
            .manifest_optional();
        if let Err(e) = embedded {
            println!("cargo::error=could not embed the Windows icon: {e}");
        }
    }
}

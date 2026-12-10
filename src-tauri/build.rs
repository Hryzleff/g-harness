fn main() {
    // `tauri-build` embeds `icons/icon.ico` into the Windows executable, but it
    // does not declare the icon as a build input. Regenerating the icon set
    // therefore left the previous purple mark inside the exe until a full
    // `cargo clean`; declare the brand files so the resource is recompiled.
    //
    // The GNU toolchain also reports `.rsrc merge failure: multiple non-default
    // manifests` on every link. That is not a duplicate in this project: the
    // Rust `x86_64-pc-windows-gnu` std always links its own application manifest
    // (longPathAware + asInvoker) and `tauri-build` legitimately adds the
    // Common-Controls 6 one, both with the single default manifest id. The
    // linker keeps one and warns about the other; the exe still carries the
    // brand icon, version info and the manifest.
    println!("cargo:rerun-if-changed=icons/icon.ico");
    println!("cargo:rerun-if-changed=icons/icon.png");
    println!("cargo:rerun-if-changed=icons/32x32.png");
    println!("cargo:rerun-if-changed=icons/128x128.png");
    println!("cargo:rerun-if-changed=icons/128x128@2x.png");
    tauri_build::build()
}

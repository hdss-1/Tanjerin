fn main() {
    slint_build::compile("ui/app.slint").expect("failed to compile Slint UI");

    // Embed the application icon + version info into the Windows executables.
    println!("cargo:rerun-if-changed=assets/tanjerin.rc");
    println!("cargo:rerun-if-changed=assets/tanjerin.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_resource::compile("assets/tanjerin.rc", embed_resource::NONE)
            .manifest_required()
            .expect("failed to embed the application icon (needs the Windows SDK rc.exe)");
    }
}

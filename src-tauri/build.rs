fn main() {
    println!("cargo:rerun-if-changed=app.manifest");
    // Without this, a build after only the icon changed keeps the old one in the exe.
    println!("cargo:rerun-if-changed=icons");
    // Tauri's own manifest, plus the console setting explained in it.
    let windows = tauri_build::WindowsAttributes::new().app_manifest(include_str!("app.manifest"));
    tauri_build::try_build(tauri_build::Attributes::new().windows_attributes(windows))
        .expect("tauri build script failed");
}

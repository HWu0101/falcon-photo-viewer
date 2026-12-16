//! Build script: embed the Windows app icon + version metadata into the .exe so it
//! shows a proper icon in Explorer / the taskbar / Alt-Tab and a version under
//! Properties → Details. Resource embedding uses `winresource` on Windows hosts.
//! The startup DLL search flag depends on the target, independent of the host. Embedding
//! failures are fatal: registered icon IDs must exist in every Windows executable.
//!
//! The interface's own build settings (element debug info for the rig, the bundled translations,
//! the `SLINT_SCALE_FACTOR` guard) live in `ui/build.rs`, beside the markup they apply to. This
//! script writes only the Rust side of the language packs (`packs.rs`).

#[cfg(windows)]
mod build_shell_icons;
#[cfg(windows)]
mod build_version;
#[expect(dead_code, reason = "the `.po` half is the interface crate's (`ui/build.rs`)")]
mod build_translations;

fn main() {
    // Windows resolves static imports before main can restrict dynamic loads.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows")
        && std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc")
    {
        println!("cargo:rustc-link-arg-bins=/DEPENDENTLOADFLAG:0x800");
    }
    let manifest = std::path::PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    build_translations::build_pack_list(&manifest.join("translations"));
    #[cfg(windows)]
    embed_windows_resources();
    // The production icon helper only; its test-only twin is built for `platform-tests`.
    #[cfg(windows)]
    build_shell_icons::build(&manifest, false);
}

#[cfg(windows)]
fn embed_windows_resources() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") { return; }
    println!("cargo:rerun-if-changed=icon.ico");
    println!("cargo:rerun-if-changed=assets/icons");
    #[expect(dead_code, reason = "the build script reads only the icon resources; the app reads the extensions")]
    mod icons { include!("assets/icons/catalog.rs"); }
    let mut res = winresource::WindowsResource::new();
    res.set_icon("icon.ico"); // Resource 1 remains the app/window icon.
    for (id, file) in icons::RESOURCES.iter().filter(|(id, _)| *id != 1) {
        res.set_icon_with_id(&format!("assets/icons/{file}"), &id.to_string());
    }
    // The version strings (FileVersion / ProductVersion) are CARGO_PKG_VERSION as it is, "2.0.0-test.22";
    // the fixed numeric fields carry a test build's number as the fourth part, 2.0.0.22 (`build_version.rs`).
    let (numeric, pre_release) =
        build_version::windows_file_version(&std::env::var("CARGO_PKG_VERSION").expect("CARGO_PKG_VERSION"));
    res.set_version_info(winresource::VersionInfo::FILEVERSION, numeric);
    res.set_version_info(winresource::VersionInfo::PRODUCTVERSION, numeric);
    if pre_release {
        res.set_version_info(winresource::VersionInfo::FILEFLAGS, winresource::VersionInfo::VS_FF_PRERELEASE);
    }
    res.set("ProductName", "Falcon Photo Viewer");
    res.set("FileDescription", "Falcon Photo Viewer");
    res.compile().expect("Windows icon/version resources must be embedded");
}

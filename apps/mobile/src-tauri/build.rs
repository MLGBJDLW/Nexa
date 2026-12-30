fn main() {
    // The Windows Android build uses NDK r27. Its linker otherwise emits
    // 4 KiB LOAD segments even on phones with 16 KiB memory pages.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("android")
        && matches!(
            std::env::var("CARGO_CFG_TARGET_ARCH").as_deref(),
            Ok("aarch64" | "x86_64")
        )
    {
        println!("cargo:rustc-link-arg-cdylib=-Wl,-z,max-page-size=16384");
        println!("cargo:rustc-link-arg-cdylib=-Wl,-z,common-page-size=16384");
    }
    tauri_build::build()
}

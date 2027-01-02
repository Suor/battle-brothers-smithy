fn main() {
    // Tests look for elements by their types.
    let is_debug = std::env::var("PROFILE").as_deref() == Ok("debug");
    let config = slint_build::CompilerConfiguration::new().with_debug_info(is_debug);
    slint_build::compile_with_config("ui/launcher.slint", config).unwrap();
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        // Windows 7 has neither, src/win7.rs stands in for them.
        println!("cargo::rustc-link-arg-bins=/DELAYLOAD:combase.dll");
        println!("cargo::rustc-link-arg-bins=/DELAYLOAD:api-ms-win-core-winrt-error-l1-1-0.dll");
        // Of the streams, which aren't for it.
        for dll in [
            "api-ms-win-core-winrt-l1-1-0", "coremessaging", "d3d11", "mf", "mfplat",
            "mfreadwrite", "mmdevapi", "ole32",
        ] {
            println!("cargo::rustc-link-arg-bins=/DELAYLOAD:{dll}.dll");
        }
        println!("cargo::rustc-link-arg-bins=delayimp.lib");
        // Explorer and the taskbar take the first icon there
        let out = std::env::var("OUT_DIR").unwrap();
        let (rc, res) = (format!("{out}/icon.rc"), format!("{out}/icon.res"));
        let icon = std::fs::canonicalize("skin/icon.ico").unwrap();
        std::fs::write(&rc, format!("1 ICON \"{}\"\n", icon.display())).unwrap();
        let made = std::process::Command::new("llvm-rc").args(["/FO", &res, &rc]).status();
        assert!(made.unwrap().success());
        println!("cargo::rustc-link-arg-bins={res}");
        println!("cargo::rerun-if-changed=skin/icon.ico");
    }
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let target = std::env::var("CARGO_CFG_TARGET_OS").unwrap();
    if target == "linux" && std::env::var_os("CARGO_FEATURE_SYSTEM_WHISPER").is_some() {
        // The launcher can be a symlink. Linux expands ORIGIN at the executable.
        println!("cargo:rustc-link-arg-bin=caelum=-Wl,-rpath,$ORIGIN");
    }
    if target != "windows" {
        return;
    }
    if std::env::var_os("CARGO_FEATURE_LOCAL").is_some() {
        // Do not let a test runner, or an earlier Windows ONNX Runtime in
        // System32, satisfy the speech runtime import at process startup.
        println!("cargo:rustc-link-lib=delayimp");
        println!("cargo:rustc-link-arg=/DELAYLOAD:sherpa-onnx-c-api.dll");
    }
    if std::env::var_os("CARGO_FEATURE_PACKAGED_SPEECH").is_some() {
        // Starting the UI or using an online provider needs neither decoder.
        for library in ["ctranslate2.dll", "transcribe.dll"] {
            println!("cargo:rustc-link-arg-bin=caelum=/DELAYLOAD:{library}");
        }
    }
    println!("cargo:rerun-if-changed=../src-tauri/icons/icon.ico");
    println!("cargo:rerun-if-changed=assets/caelum.rc");
    let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap()).join("caelum.res");
    let status = std::process::Command::new("rc.exe")
        .args(["/nologo", "/fo"])
        .arg(&out)
        .arg("assets/caelum.rc")
        .status()
        .expect("Windows SDK rc.exe required");
    assert!(status.success(), "Could not compile Windows resources");
    println!("cargo:rustc-link-arg-bin=caelum={}", out.display());
}

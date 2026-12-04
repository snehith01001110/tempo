//! Compiles the C++ time-stretcher (Signalsmith Stretch, vendored under `vendor/`, MIT) and the
//! C interface `src/ffi.rs` calls (`cpp/stretch.cpp`).

fn main() {
    println!("cargo::rerun-if-changed=cpp/stretch.cpp");
    println!("cargo::rerun-if-changed=vendor");
    cc::Build::new()
        .cpp(true)
        .std("c++14")
        .file("cpp/stretch.cpp")
        .include("vendor")
        // The same code in every profile: dev tests render what release plays.
        .opt_level(3)
        .warnings(false)
        .compile("dj_stretch");
}

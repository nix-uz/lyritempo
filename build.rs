fn main() {
    println!("cargo:rerun-if-changed=native");
    let mut build = cc::Build::new();
    match std::env::var("CARGO_CFG_TARGET_OS").unwrap().as_str() {
        "linux" => {
            let pango = pkg_config::Config::new()
                .cargo_metadata(false)
                .probe("pangocairo")
                .expect(
                    "Install the Pango and Cairo development files (libpango1.0-dev on Debian)",
                );
            build
                .includes(pango.include_paths)
                .file("native/linux.c")
                .compile("lyri_text");
            pkg_config::probe_library("pangocairo").unwrap();
        }
        "macos" => {
            build.file("native/macos.c").compile("lyri_text");
            for framework in ["CoreText", "CoreGraphics", "CoreFoundation"] {
                println!("cargo:rustc-link-lib=framework={framework}");
            }
        }
        "windows" => {
            build.file("native/windows.c").compile("lyri_text");
            println!("cargo:rustc-link-lib=gdi32");
            println!("cargo:rustc-link-lib=usp10");
        }
        _ => panic!("Unsupported desktop platform"),
    }
}

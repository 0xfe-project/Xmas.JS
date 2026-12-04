//! TinyCC, for xmas:ffi's `cc()`: compiled from `third_party/tinycc` into the binary, only when the
//! `ffi` feature is on (see docs/ffi.md). The default build runs this and does nothing.

fn main() {
    println!("cargo::rustc-check-cfg=cfg(xmas_tcc)");
    println!("cargo::rerun-if-changed=build.rs");
    #[cfg(feature = "ffi")]
    tinycc();
}

#[cfg(feature = "ffi")]
fn tinycc() {
    let arch = std::env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();
    let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    // TinyCC generates code for the target it was built for, so it is built for the target xmas
    // is. Targets it has no code generator for build without cc(), which then says so.
    let target = match arch.as_str() {
        "x86_64" => "TCC_TARGET_X86_64",
        "aarch64" => "TCC_TARGET_ARM64",
        _ => {
            println!("cargo::warning=xmas:ffi: TinyCC has no code generator for {arch}; cc() is left out");
            return;
        }
    };
    println!("cargo::rerun-if-changed=third_party/tinycc");
    println!("cargo::rerun-if-changed=src/modules/ffi_cc.c");
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR"));
    // What tcc's configure would write. Predefined macros are compiled in (tccdefs_.h, made from
    // include/tccdefs.h by tcc's own c2str), so tcc reads no file of its own at run time; no
    // backtrace and no bounds checking, which would need libtcc1 and its runtime objects.
    std::fs::write(
        out.join("config.h"),
        "#define TCC_VERSION \"0.9.28rc\"\n\
         #define CONFIG_TCC_PREDEFS 1\n\
         #define CONFIG_TCC_BACKTRACE 0\n\
         #define CONFIG_TCC_BCHECK 0\n\
         #define TCC_LIBTCC1 \"\"\n",
    )
    .expect("write config.h");
    let mut build = cc::Build::new();
    build
        .file("src/modules/ffi_cc.c")
        .include(&out)
        .include("third_party/tinycc")
        .define(target, None)
        .define("ONE_SOURCE", "1")
        .warnings(false)
        .opt_level(2);
    match os.as_str() {
        "windows" => {
            build.define("TCC_TARGET_PE", None);
            build.define("_CRT_SECURE_NO_WARNINGS", None);
        }
        "macos" => {
            build.define("TCC_TARGET_MACHO", None);
        }
        _ => {}
    }
    build.compile("xmas_tcc");
    if os == "linux" {
        // tcc's lock (pthread) and dlsym; both are in libc on glibc 2.34 and later, and in their
        // own libraries before.
        println!("cargo::rustc-link-lib=dl");
        println!("cargo::rustc-link-lib=pthread");
        println!("cargo::rustc-link-lib=m");
    }
    println!("cargo::rustc-cfg=xmas_tcc");
}

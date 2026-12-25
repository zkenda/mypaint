//! Gives the app a full-size stack on Windows.

/// What Linux and macOS give a program's main thread. Windows gives 1 MiB, which menus and pickers
/// inside panels inside windows can use up: PhotoCraft, with the same interface library, crashed on
/// that.
const MAIN_STACK: u32 = 8 * 1024 * 1024;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo:rustc-link-arg-bins=/STACK:{MAIN_STACK}");
    } else {
        println!("cargo:rustc-link-arg-bins=-Wl,--stack,{MAIN_STACK}");
    }
}

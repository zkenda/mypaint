//! Linker settings for Windows, where the defaults would let the app fail. Both come from
//! PhotoCraft, which met these on users' machines with the same engine and interface library.

/// What Linux and macOS give a program's main thread. Windows gives 1 MiB, which menus and pickers
/// inside panels inside windows can use up.
const MAIN_STACK: u32 = 8 * 1024 * 1024;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    match std::env::var("CARGO_CFG_TARGET_ENV").as_deref() {
        Ok("msvc") => {
            println!("cargo:rustc-link-arg-bins=/STACK:{MAIN_STACK}");
            // The engine can print, this app never does. Some Windows editions lack these two, and
            // the app would not start there at all if they were loaded with it.
            println!("cargo:rustc-link-arg-bins=/DELAYLOAD:windows.data.pdf.dll");
            println!("cargo:rustc-link-arg-bins=/DELAYLOAD:prntvpt.dll");
            println!("cargo:rustc-link-arg-bins=delayimp.lib");
        }
        _ => println!("cargo:rustc-link-arg-bins=-Wl,--stack,{MAIN_STACK}"),
    }
}

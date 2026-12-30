//! FantasyMapCraft in a browser: the editor in a page. `packaging/web/package.sh` builds it; as a program of a computer's own it
//! only says so.

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

#[cfg(target_arch = "wasm32")]
mod files;
#[cfg(target_arch = "wasm32")]
mod page;

#[cfg(target_arch = "wasm32")]
fn main() {
    page::start();
}

#[cfg(not(target_arch = "wasm32"))]
fn main() -> std::process::ExitCode {
    eprintln!("This is the part of FantasyMapCraft that runs in a browser: build it with packaging/web/package.sh, or run fantasymapcraft.");
    std::process::ExitCode::FAILURE
}

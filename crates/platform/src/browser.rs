//! Opens one of the project's pages in the system's browser, and no other address ([`about::is_ours`]).
//!
//! No shell reads the address: it is one argument of the program that opens pages, and only plain characters are in it.

use std::sync::mpsc::{Receiver, channel};

use crate::about;

/// Opens `address`; what came of it arrives once it is known. A browser that stays in the foreground may tell only as it is closed, so nobody waits
/// for the answer. On Windows a page that did not open is told by the system itself.
pub fn open(address: &str) -> Receiver<Result<(), String>> {
    let (tell, told) = channel();
    if about::is_ours(address) {
        site::open(address, tell);
    } else {
        // Its receiver is here.
        let _ = tell.send(Err("only the project's pages are opened".to_owned()));
    }
    told
}

#[cfg(not(target_arch = "wasm32"))]
mod site {
    use std::process::{Command, Stdio};
    use std::sync::mpsc::Sender;

    pub(super) fn open(address: &str, tell: Sender<Result<(), String>>) {
        run(opener(), address, tell);
    }

    fn opener() -> Command {
        #[cfg(test)]
        if let Some(program) = super::tests::opener() {
            return Command::new(program);
        }
        if cfg!(target_os = "macos") {
            Command::new("/usr/bin/open")
        } else if cfg!(windows) {
            // Not `start`, which is the shell's.
            let windows = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
            let mut c = Command::new(std::path::Path::new(&windows).join("System32").join("rundll32.exe"));
            c.arg("url.dll,FileProtocolHandler");
            c
        } else {
            Command::new("xdg-open")
        }
    }

    /// Starts `opener` in the thread that waits for it: without a thread nothing is started, and nothing is left that nobody waited for.
    pub(super) fn run(mut opener: Command, address: &str, tell: Sender<Result<(), String>>) {
        opener.arg(address).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        let failed = tell.clone();
        let opens = move || {
            let said = match opener.status() {
                Ok(status) if status.success() => Ok(()),
                Ok(status) => Err(status.to_string()),
                Err(e) => Err(e.to_string()),
            };
            // Nobody listens any more when another page was asked for since.
            let _ = tell.send(said);
        };
        if let Err(e) = std::thread::Builder::new().name("browser".into()).spawn(opens) {
            let _ = failed.send(Err(e.to_string()));
        }
    }
}

#[cfg(target_arch = "wasm32")]
mod site {
    use std::sync::mpsc::Sender;

    /// A new tab. A browser that holds pop-up windows back gives none.
    pub(super) fn open(address: &str, tell: Sender<Result<(), String>>) {
        let opened = web_sys::window().and_then(|w| w.open_with_url_and_target(address, "_blank").ok().flatten());
        let _ = tell.send(opened.map(|_| ()).ok_or_else(|| "the browser opened no tab".to_owned()));
    }
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    use super::*;

    thread_local!(static OPENER: std::cell::RefCell<Option<std::path::PathBuf>> = const { std::cell::RefCell::new(None) });

    pub(super) fn opener() -> Option<std::path::PathBuf> {
        OPENER.with_borrow(Clone::clone)
    }

    /// The program that opens pages runs for the project's own pages, and never for another address.
    #[cfg(unix)]
    #[test]
    fn no_opener_runs_for_an_address_that_is_not_the_projects() {
        let program = std::env::temp_dir().join(format!("fmc-opener-{}", std::process::id()));
        let opened = program.with_extension("opened");
        let mut makes = std::process::Command::new("/bin/sh");
        makes.args(["-c", r#"printf '#!/bin/sh\necho "$1" >>%s\n' "$2" >"$1"; chmod 755 "$1""#, "sh"]).arg(&program).arg(&opened);
        assert!(makes.status().unwrap().success());
        OPENER.set(Some(program.clone()));
        let climbs = format!("{}/../another", about::PROJECT);
        for other in ["https://example.org", "file:///etc/passwd", &climbs, "-x", ""] {
            assert!(open(other).recv().unwrap().is_err(), "{other}");
        }
        assert!(!opened.exists());
        assert!(open(about::MANUAL).recv_timeout(std::time::Duration::from_secs(60)).unwrap().is_ok());
        assert_eq!(std::fs::read_to_string(&opened).unwrap().trim(), about::MANUAL);
        std::fs::remove_file(program).unwrap();
        std::fs::remove_file(opened).unwrap();
    }

    /// A program that opens pages and is not there, or fails, is told; one that does it is too.
    #[cfg(unix)]
    #[test]
    fn a_browser_that_did_not_open_is_told() {
        let of = |program: &str| {
            let (tell, told) = channel();
            site::run(std::process::Command::new(program), "https://example.org", tell);
            told.recv_timeout(std::time::Duration::from_secs(60)).unwrap()
        };
        assert!(of("true").is_ok());
        assert!(of("false").is_err() && of("no-such-program-to-open-pages").is_err());
    }
}

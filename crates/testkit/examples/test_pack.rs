//! Writes the two versions of the test pack ([`fantasymapcraft_testkit::test_pack`]) into a folder.
//!
//! `cargo run -p fantasymapcraft-testkit --example test_pack -- FOLDER`

use fantasymapcraft_testkit::test_pack;

fn main() -> Result<(), String> {
    let folder = std::env::args_os().nth(1).map(std::path::PathBuf::from).ok_or("give the folder to write them into")?;
    for version in [1, 2] {
        let (bytes, _) = test_pack::file(version)?;
        let to = folder.join(format!("test-pack-{version}.fmpack"));
        std::fs::write(&to, bytes).map_err(|e| format!("{}: {e}", to.display()))?;
        println!("{}", to.display());
    }
    Ok(())
}

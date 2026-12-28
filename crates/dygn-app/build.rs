//! Gives the Windows program its icon and its version.

use std::error::Error;
use std::path::Path;
use std::{env, fs};

fn main() -> Result<(), Box<dyn Error>> {
    println!("cargo::rerun-if-changed=windows");
    if env::var("CARGO_CFG_TARGET_OS")? != "windows" {
        return Ok(());
    }
    let version = env::var("CARGO_PKG_VERSION")?;
    let resource = fs::read_to_string("windows/dygn.rc")?
        .replace("@NUMBERS@", &format!("{},0", version.replace('.', ",")))
        .replace("@VERSION@", &version);
    let file = Path::new(&env::var("OUT_DIR")?).join("dygn.rc");
    fs::write(&file, resource)?;
    embed_resource::compile(&file, embed_resource::ParamsIncludeDirs(["windows"]))
        .manifest_required()?;
    Ok(())
}

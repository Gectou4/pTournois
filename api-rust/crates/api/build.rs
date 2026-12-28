//! Convertit le contrat en JSON, pour l'embarquer dans le binaire.

use std::path::Path;
use std::{env, error, fs};

const CONTRACT: &str = "../../../contract/openapi.yaml";

fn main() -> Result<(), Box<dyn error::Error>> {
    println!("cargo::rerun-if-changed={CONTRACT}");
    let document: serde_json::Value = yaml_serde::from_str(&fs::read_to_string(CONTRACT)?)?;
    let target = env::var_os("OUT_DIR").ok_or("OUT_DIR absent")?;
    fs::write(Path::new(&target).join("openapi.json"), serde_json::to_vec(&document)?)?;
    Ok(())
}

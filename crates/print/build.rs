//! Takes the braille tables Lumenna offers out of every one liblouis has, with what they include, so
//! that an app carries some 250 KB of them and not three megabytes.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::PathBuf;

/// The tables offered (`braille::TABLES`).
const OFFERED: [&str; 2] = ["en-ueb-g1.ctb", "en-ueb-g2.ctb"];

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    let mut tables: BTreeMap<String, String> = BTreeMap::new();
    let mut wanted: Vec<String> = OFFERED.iter().map(|&name| name.to_owned()).collect();
    while let Some(name) = wanted.pop() {
        if tables.contains_key(&name) {
            continue;
        }
        let text = louis_tables::get(&name).unwrap_or_else(|| panic!("louis-tables has no {name}"));
        wanted.extend(text.lines().filter_map(|line| line.trim().strip_prefix("include ")?.split_whitespace().next().map(str::to_owned)));
        tables.insert(name, text);
    }
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("cargo sets it"));
    let mut code = String::from("&[");
    for (name, text) in tables {
        std::fs::write(out.join(&name), text).expect("the build's own folder is written");
        write!(code, "({name:?}, include_str!(concat!(env!(\"OUT_DIR\"), \"/\", {name:?}))),").expect("a string takes it");
    }
    code.push(']');
    std::fs::write(out.join("tables.rs"), code).expect("the build's own folder is written");
}

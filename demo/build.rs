//! Puts every file of `assets` into the program, and the names of the requests that TDLib only
//! says "ok" to.

use std::fmt::Write;

const SCHEME: &str = "../vendor/tdlib-rs/tl/api.tl";

fn main() {
    write_requests();
    println!("cargo:rerun-if-changed=assets");
    let mut names: Vec<_> = std::fs::read_dir("assets")
        .expect("assets exists")
        .flatten()
        .map(|entry| entry.path())
        .collect();
    names.sort();
    let mut list = String::from("pub(crate) const ASSETS: &[(&str, &[u8])] = &[\n");
    for path in names {
        println!("cargo:rerun-if-changed={}", path.display());
        let path = path.canonicalize().expect("the asset exists");
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        writeln!(list, "({name:?}, include_bytes!({path:?})),").expect("a string takes it");
    }
    list.push_str("];\n");
    let out = std::env::var("OUT_DIR").expect("cargo sets OUT_DIR");
    std::fs::write(format!("{out}/assets.rs"), list).expect("OUT_DIR can be written");
}

fn write_requests() {
    println!("cargo:rerun-if-changed={SCHEME}");
    let scheme = std::fs::read_to_string(SCHEME).expect("the scheme exists");
    let functions = scheme.split("---functions---").nth(1).unwrap_or_default();
    let mut names: Vec<&str> = functions
        .lines()
        .filter(|line| line.ends_with(" = Ok;"))
        .filter_map(|line| line.split(' ').next())
        .collect();
    names.sort_unstable();
    let list = format!("const OK_REQUESTS: &[&str] = &{names:?};\n");
    let out = std::env::var("OUT_DIR").expect("cargo sets OUT_DIR");
    std::fs::write(format!("{out}/requests.rs"), list).expect("OUT_DIR can be written");
}

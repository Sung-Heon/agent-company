#[allow(dead_code)]
mod provenance {
    include!("../../vendor/overlord/build-provenance.rs");
}

use std::{env, path::Path};

fn main() {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let repo = manifest.join("../..");
    let source = provenance::source_hash(&repo).unwrap_or_default();
    println!("cargo:rustc-env=AC_OVERLORD_SOURCE_HASH={source}");
    provenance::emit_watched(&repo);
    println!("cargo:rerun-if-changed=build.rs");
}

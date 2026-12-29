// Shared by the Overlord and ac build scripts. It hashes the fixed vendor build inputs and the
// generated dashboard without git, paths or executable identity. Included by both build scripts.
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    io::Write,
    path::{Path, PathBuf},
};

const SCHEME: &str = "overlord-source-v2";
const OVERLORD: &str = "vendor/overlord";
const ROOTS: &[&str] = &[
    "src",
    "crates/overlord-core/src",
    "assets",
    "web/src",
    "web/vendor",
];
const FILES: &[&str] = &[
    "Cargo.toml",
    "Cargo.lock",
    "build.rs",
    "build-provenance.rs",
    "crates/overlord-core/Cargo.toml",
    "package.json",
    "vite.config.ts",
    "tsconfig.json",
    "web/index.html",
    "web/design.html",
    "web/icon-180.png",
    "web/icon-512.png",
];
const REPO_FILES: &[&str] = &[
    "package.json",
    "pnpm-lock.yaml",
    "pnpm-workspace.yaml",
    "rust-toolchain.toml",
    ".cargo/config.toml",
];

fn walk(directory: &Path, found: &mut Vec<PathBuf>) -> Option<()> {
    let mut entries = fs::read_dir(directory)
        .ok()?
        .collect::<std::io::Result<Vec<_>>>()
        .ok()?;
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let path = entry.path();
        let kind = entry.file_type().ok()?;
        if kind.is_dir() {
            found.push(path.clone());
            walk(&path, found)?;
        } else if kind.is_file() {
            found.push(path);
        }
    }
    Some(())
}

/// Relative paths from the repository root of every file and directory that determines the
/// vendor build input. Directories are included too, so a new file is a watched change.
pub fn watched_paths(repo_root: &Path) -> Vec<String> {
    let mut paths = Vec::new();
    for file in FILES {
        let relative = format!("{OVERLORD}/{file}");
        if repo_root.join(&relative).is_file() {
            paths.push(relative);
        }
    }
    for file in REPO_FILES {
        if repo_root.join(file).is_file() {
            paths.push((*file).to_owned());
        }
    }
    for root in ROOTS {
        let relative = format!("{OVERLORD}/{root}");
        let directory = repo_root.join(&relative);
        if directory.is_dir() {
            paths.push(relative);
            let mut entries = Vec::new();
            if walk(&directory, &mut entries).is_some() {
                for path in entries {
                    if let Ok(relative) = path.strip_prefix(repo_root) {
                        paths.push(relative.to_string_lossy().into_owned());
                    }
                }
            }
        }
    }
    paths.sort();
    paths.dedup();
    paths
}

fn hex<B: AsRef<[u8]>>(bytes: B) -> String {
    bytes
        .as_ref()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn digest_bytes(hash: &mut Sha256, name: &str, bytes: &[u8]) {
    hash.update((name.len() as u64).to_le_bytes());
    hash.update(name.as_bytes());
    hash.update((bytes.len() as u64).to_le_bytes());
    hash.update(bytes);
}

pub fn source_hash(repo_root: &Path) -> Option<String> {
    let mut hash = Sha256::new();
    hash.update(SCHEME.as_bytes());
    let mut any = false;
    for relative in watched_paths(repo_root) {
        let path = repo_root.join(&relative);
        let meta = fs::symlink_metadata(&path).ok()?;
        if !meta.is_file() {
            continue;
        }
        let bytes = fs::read(&path).ok()?;
        digest_bytes(&mut hash, &relative, &bytes);
        any = true;
    }
    any.then(|| hex(hash.finalize()))
}

/// Relative paths under `web/dist` that the Overlord binary embeds and serves.
pub fn asset_paths(repo_root: &Path) -> Option<Vec<String>> {
    let root = repo_root.join(OVERLORD).join("web/dist");
    if !root.join("index.html").is_file() {
        return None;
    }
    let mut found = vec!["index.html".to_owned()];
    if root.join("design.html").is_file() {
        found.push("design.html".into());
    }
    let mut entries = fs::read_dir(root.join("assets"))
        .ok()?
        .collect::<std::io::Result<Vec<_>>>()
        .ok()?;
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        if entry.file_type().ok()?.is_file() {
            found.push(format!("assets/{}", entry.file_name().to_string_lossy()));
        }
    }
    found.sort();
    Some(found)
}

pub fn dist_hash(repo_root: &Path) -> Option<String> {
    let root = repo_root.join(OVERLORD).join("web/dist");
    let mut hash = Sha256::new();
    hash.update(SCHEME.as_bytes());
    hash.update(b"dashboard");
    for relative in asset_paths(repo_root)? {
        let bytes = fs::read(root.join(&relative)).ok()?;
        digest_bytes(&mut hash, &relative, &bytes);
    }
    Some(hex(hash.finalize()))
}

fn stamp_path(repo_root: &Path) -> PathBuf {
    repo_root.join(OVERLORD).join("web/dist/.provenance")
}

fn write_stamp_parts(repo_root: &Path, source: &str, dashboard: &str) -> Option<()> {
    let directory = repo_root.join(OVERLORD).join("web/dist");
    let temporary = directory.join(format!(".provenance.tmp-{}", std::process::id()));
    let mut file = fs::File::create(&temporary).ok()?;
    writeln!(file, "{source}\n{dashboard}").ok()?;
    file.sync_all().ok()?;
    drop(file);
    fs::rename(&temporary, stamp_path(repo_root)).ok()?;
    Some(())
}

/// Remove any earlier verification before regenerating the dashboard.
pub fn clear_stamp(repo_root: &Path) {
    let _ = fs::remove_file(stamp_path(repo_root));
}

/// Written only after the real dashboard build and check succeed.
pub fn write_stamp(repo_root: &Path) -> Option<(String, String)> {
    let source = source_hash(repo_root)?;
    let dashboard = dist_hash(repo_root)?;
    write_stamp_parts(repo_root, &source, &dashboard)?;
    Some((source, dashboard))
}

/// Stamp the dashboard only when its source inputs did not change while it was generated.
pub fn write_stamp_unchanged(repo_root: &Path, before: &str) -> Option<(String, String)> {
    let source = source_hash(repo_root)?;
    let dashboard = dist_hash(repo_root)?;
    if source != before {
        return None;
    }
    write_stamp_parts(repo_root, &source, &dashboard)?;
    Some((source, dashboard))
}

pub fn stamp_matches(repo_root: &Path, source: &str, dashboard: &str) -> bool {
    let Ok(text) = fs::read_to_string(stamp_path(repo_root)) else {
        return false;
    };
    let mut lines = text.lines();
    lines.next() == Some(source) && lines.next() == Some(dashboard) && lines.next().is_none()
}

pub fn feature_hash(source: &str) -> String {
    let mut features: Vec<String> = env::vars()
        .filter(|(name, value)| name.starts_with("CARGO_FEATURE_") && !value.is_empty())
        .map(|(name, _)| name)
        .collect();
    features.sort();
    features.dedup();
    if features.is_empty() {
        return source.to_owned();
    }
    let mut hash = Sha256::new();
    hash.update(source.as_bytes());
    for feature in features {
        hash.update([0]);
        hash.update(feature.as_bytes());
    }
    hex(hash.finalize())
}

pub fn verified_source(repo_root: &Path) -> Option<String> {
    let source = source_hash(repo_root)?;
    let dashboard = dist_hash(repo_root)?;
    stamp_matches(repo_root, &source, &dashboard).then(|| feature_hash(&source))
}

/// Emit the source and directory paths Cargo must watch for the vendor build input.
pub fn emit_watched(repo_root: &Path) {
    for relative in watched_paths(repo_root) {
        println!("cargo:rerun-if-changed=../../{relative}");
    }
}

/// Emit the generated dashboard and stamp paths Cargo must watch.
pub fn emit_dashboard(repo_root: &Path) {
    for relative in asset_paths(repo_root).unwrap_or_default() {
        println!("cargo:rerun-if-changed=../../{OVERLORD}/web/dist/{relative}");
    }
    for path in [
        "vendor/overlord/web/dist",
        "vendor/overlord/web/dist/.provenance",
    ] {
        println!("cargo:rerun-if-changed=../../{path}");
    }
}

pub fn valid_identity(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

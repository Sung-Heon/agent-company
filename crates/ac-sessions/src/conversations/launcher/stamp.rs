use super::Result;
use sha2_10::{Digest, Sha256};
use std::{
    env,
    fs::{self, File},
    io,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};

const SOURCE_MARKS: &str = ".tools/context-sources";

pub(super) fn entry(path: &Path) -> Result<String> {
    let name = path.to_str().ok_or("non-UTF8 hook path")?;
    if name.contains(['\n', '\\']) {
        return Err("unsupported hook path".into());
    }
    let mut hash = Sha256::new();
    io::copy(&mut File::open(path)?, &mut hash)?;
    Ok(format!("{:x}  {name}\n", hash.finalize()))
}

fn source_files() -> Result<Vec<PathBuf>> {
    fn gather(dir: &Path, files: &mut Vec<PathBuf>) -> Result<()> {
        for item in fs::read_dir(dir)? {
            let item = item?;
            let path = item.path();
            if item.file_type()?.is_dir() {
                gather(&path, files)?
            } else if matches!(
                path.extension().and_then(|x| x.to_str()),
                Some("rs" | "sql")
            ) {
                files.push(path)
            }
        }
        Ok(())
    }
    let mut files = vec![];
    for dir in fs::read_dir("crates")? {
        let dir = dir?.path();
        if dir.join("Cargo.toml").is_file() {
            files.push(dir.join("Cargo.toml"));
            gather(&dir.join("src"), &mut files)?;
        }
    }
    files.extend(
        ac_agents::ids()
            .filter_map(ac_agents::agent)
            .map(|a| PathBuf::from(a.hook_settings())),
    );
    files.sort();
    files.extend(
        [
            "vendor/overlord/src/file_state/input_box/row.rs",
            "tools/xtask/checks.rs",
            "tools/xtask/main.rs",
            "tools/xtask/process.rs",
            "Cargo.toml",
            "Cargo.lock",
            "rust-toolchain.toml",
        ]
        .map(PathBuf::from),
    );
    Ok(files)
}

pub(super) fn sources() -> Result<String> {
    source_files()?.iter().map(|p| entry(p)).collect()
}

pub(super) fn link_and_target_stamp(files: &[PathBuf]) -> Result<String> {
    let mut stamp = String::new();
    for path in files {
        for m in [path.symlink_metadata()?, path.metadata()?] {
            stamp.push_str(&format!(
                "{} {} {} {} {} {} {}\n",
                path.display(),
                m.len(),
                m.ino(),
                m.mtime(),
                m.mtime_nsec(),
                m.ctime(),
                m.ctime_nsec()
            ));
        }
    }
    Ok(stamp)
}

pub(super) fn source_stamp() -> Result<String> {
    link_and_target_stamp(&source_files()?)
}
fn remembered(mark: &Path, record: &str, confirm: impl FnOnce() -> bool) -> bool {
    if fs::read_to_string(mark).is_ok_and(|seen| seen == record) {
        return true;
    }
    if !confirm() {
        return false;
    }
    let _ = mark
        .parent()
        .map_or(Ok(()), fs::create_dir_all)
        .and_then(|()| fs::write(mark, record));
    true
}
pub(super) fn source_fresh(dir: &Path, checkout: &Path, stamp: &Result<String>) -> bool {
    let (Ok(stamp), Ok(saved)) = (stamp, fs::read_to_string(dir.join("source.manifest"))) else {
        return false;
    };
    let mut who = Sha256::new();
    who.update(checkout.as_os_str().as_encoded_bytes());
    let mark = Path::new(SOURCE_MARKS).join(format!("{:x}", who.finalize()));
    let record = crate::storage::digest(format!("{}\n{saved}\n{stamp}", dir.display()).as_bytes());
    remembered(&mark, &record, || {
        let hashed = env::current_dir().ok().and_then(|back| {
            env::set_current_dir(checkout).ok()?;
            let hashed = sources();
            env::set_current_dir(back).ok()?;
            hashed.ok()
        });
        hashed.is_some_and(|now| now == saved)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn a_confirmed_record_is_trusted_until_the_record_changes() {
        let temp = tempfile::tempdir().unwrap();
        let mark = temp.path().join("marks/checkout");
        let calls = Cell::new(0);
        let confirm = |ok: bool| {
            let calls = &calls;
            move || {
                calls.set(calls.get() + 1);
                ok
            }
        };
        assert!(remembered(&mark, "one", confirm(true)));
        assert!(remembered(&mark, "one", confirm(false)));
        assert_eq!(calls.get(), 1, "the second hook must not confirm again");
        assert!(!remembered(&mark, "two", confirm(false)));
        assert_eq!(calls.get(), 2, "a changed record must be confirmed anew");
        assert!(
            !remembered(&mark, "two", confirm(false)),
            "a refused record is never remembered"
        );
        assert_eq!(calls.get(), 3);
        assert!(
            remembered(&mark, "one", confirm(false)),
            "the old record still stands"
        );
    }

    #[test]
    fn rewriting_a_source_or_its_link_target_changes_its_stamp_even_at_the_same_size() {
        let temp = tempfile::tempdir().unwrap();
        let (target, link) = (temp.path().join("real.rs"), temp.path().join("link.rs"));
        fs::write(&target, "fn one() {}").unwrap();
        std::os::unix::fs::symlink(&target, &link).unwrap();
        let other = temp.path().join("other.rs");
        fs::write(&other, "fn other() {}").unwrap();
        for path in [target.clone(), link] {
            let files = [path, other.clone()];
            let before = link_and_target_stamp(&files).unwrap();
            assert_eq!(link_and_target_stamp(&files).unwrap(), before);
            std::thread::sleep(std::time::Duration::from_millis(20));
            fs::write(&target, "fn two() {}").unwrap();
            assert_ne!(link_and_target_stamp(&files).unwrap(), before);
        }
        fs::rename(&target, temp.path().join("gone")).unwrap();
        for name in ["real.rs", "link.rs"] {
            assert!(link_and_target_stamp(&[temp.path().join(name)]).is_err());
        }
    }
}

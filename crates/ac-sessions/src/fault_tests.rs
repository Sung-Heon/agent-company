use super::private_runtime_dir;
use std::{
    fs,
    os::unix::fs::{MetadataExt, PermissionsExt, symlink},
};

#[test]
fn private_runtime_dir_creates_0700_directory_and_verifies_owner_and_mode() {
    let temp = tempfile::tempdir().unwrap();
    let uid = rustix::process::getuid().as_raw();
    let run = temp.path().join(".local/state/agent-company/run");

    assert_eq!(private_runtime_dir(&run, uid, false), None);
    assert!(!run.exists());

    assert_eq!(private_runtime_dir(&run, uid, true), Some(run.clone()));
    let meta = fs::symlink_metadata(&run).unwrap();
    assert!(meta.is_dir());
    assert_eq!(meta.uid(), uid);
    assert_eq!(meta.mode() & 0o7777, 0o700);
    assert_eq!(private_runtime_dir(&run, uid, false), Some(run.clone()));

    assert_eq!(private_runtime_dir(&run, uid.wrapping_add(1), false), None);
    assert_eq!(private_runtime_dir(&run, uid.wrapping_add(1), true), None);

    fs::set_permissions(&run, fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(private_runtime_dir(&run, uid, false), None);
    assert_eq!(private_runtime_dir(&run, uid, true), None);
}

#[test]
fn private_runtime_dir_rejects_symlinks_and_files() {
    let temp = tempfile::tempdir().unwrap();
    let uid = rustix::process::getuid().as_raw();

    let target = temp.path().join("target");
    fs::create_dir(&target).unwrap();
    fs::set_permissions(&target, fs::Permissions::from_mode(0o700)).unwrap();

    let linked_run = temp.path().join("a/agent-company/run");
    fs::create_dir_all(linked_run.parent().unwrap()).unwrap();
    symlink(&target, &linked_run).unwrap();
    assert_eq!(private_runtime_dir(&linked_run, uid, false), None);
    assert_eq!(private_runtime_dir(&linked_run, uid, true), None);

    let linked_parent = temp.path().join("b/agent-company");
    fs::create_dir_all(linked_parent.parent().unwrap()).unwrap();
    symlink(&target, &linked_parent).unwrap();
    let under_linked_parent = linked_parent.join("run");
    assert_eq!(private_runtime_dir(&under_linked_parent, uid, true), None);

    let file_run = temp.path().join("c/agent-company/run");
    fs::create_dir_all(file_run.parent().unwrap()).unwrap();
    fs::write(&file_run, b"not a dir").unwrap();
    assert_eq!(private_runtime_dir(&file_run, uid, false), None);
    assert_eq!(private_runtime_dir(&file_run, uid, true), None);
}

use std::{
    fs::{File, TryLockError},
    io,
    ops::{Deref, DerefMut},
};

pub struct FileLock(File);

impl FileLock {
    pub fn wait(file: File) -> io::Result<Self> {
        file.lock()?;
        Ok(Self(file))
    }

    pub fn attempt(file: File) -> Result<Self, TryLockError> {
        file.try_lock()?;
        Ok(Self(file))
    }

    pub fn shared(file: File) -> io::Result<Self> {
        file.lock_shared()?;
        Ok(Self(file))
    }

    pub fn attempt_shared(file: File) -> Result<Self, TryLockError> {
        file.try_lock_shared()?;
        Ok(Self(file))
    }
}

impl Deref for FileLock {
    type Target = File;

    fn deref(&self) -> &File {
        &self.0
    }
}

impl DerefMut for FileLock {
    fn deref_mut(&mut self) -> &mut File {
        &mut self.0
    }
}

impl Drop for FileLock {
    fn drop(&mut self) {
        // A concurrent fork can retain the open file description until exec.
        // End this pass's lock even while that duplicate remains open.
        let _ = self.0.unlock();
    }
}

#[test]
fn readers_keep_a_writer_out_until_the_last_ends_even_while_a_copy_stays_open() {
    let file = tempfile::NamedTempFile::new().unwrap();
    let open = || file.reopen().unwrap();
    let first = FileLock::shared(open()).unwrap();
    assert!(FileLock::attempt(open()).is_err());
    let second = FileLock::attempt_shared(open()).unwrap();
    drop(first);
    assert!(FileLock::attempt(open()).is_err());
    let _copy = second.try_clone().unwrap();
    drop(second);
    FileLock::attempt(open()).unwrap();
}

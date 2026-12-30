use ac_agents::usage::{KnownFile, SubagentExpected, file_identity, file_mtime_ns};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

#[derive(Default, Serialize, Deserialize)]
pub(super) struct Cursor {
    pub(super) offset: u64,
    pub(super) high: [u64; 4],
    pub(super) missing: [bool; 4],
    pub(super) model: String,
    pub(super) provider: String,
    pub(super) gaps: bool,
    #[serde(default)]
    pub(super) open_calls: BTreeSet<String>,
    #[serde(default)]
    pub(super) open_expectations: BTreeMap<String, SubagentExpected>,
    #[serde(default)]
    pub(super) file_size: Option<u64>,
    #[serde(default)]
    pub(super) file_mtime_ns: Option<i64>,
    #[serde(default)]
    pub(super) file_dev: Option<u64>,
    #[serde(default)]
    pub(super) file_ino: Option<u64>,
    #[serde(default)]
    pub(super) file_path: Option<String>,
    #[serde(skip)]
    pub(super) pending: bool,
}

impl Cursor {
    pub(super) fn skip_record(&mut self) {
        self.gaps = true;
        self.missing = [true; 4];
    }

    pub(super) fn known_file(&self) -> Option<KnownFile> {
        Some(KnownFile {
            path: PathBuf::from(self.file_path.as_ref()?),
            size: self.file_size?,
            mtime_ns: self.file_mtime_ns?,
            identity: self.file_dev.zip(self.file_ino),
        })
    }

    pub(super) fn record_file(&mut self, path: &Path, meta: &fs::Metadata) {
        self.file_size = Some(meta.len());
        self.file_mtime_ns = file_mtime_ns(meta);
        let identity = file_identity(meta);
        self.file_dev = identity.map(|(dev, _)| dev);
        self.file_ino = identity.map(|(_, ino)| ino);
        self.file_path = Some(path.to_string_lossy().into_owned());
    }

    pub(super) fn replaced(&self, meta: &fs::Metadata) -> bool {
        matches!(
            (self.file_dev.zip(self.file_ino), file_identity(meta)),
            (Some(saved), Some(current)) if saved != current
        )
    }

    pub(super) fn unchanged(&self, path: &Path) -> bool {
        let Ok(meta) = fs::symlink_metadata(path) else {
            return false;
        };
        if !meta.is_file() {
            return false;
        }
        let size = meta.len();
        let Some(mtime_ns) = file_mtime_ns(&meta) else {
            return false;
        };
        let identity = file_identity(&meta);
        !self.pending
            && self.offset == size
            && self.file_size == Some(size)
            && self.file_mtime_ns == Some(mtime_ns)
            && (identity.is_none() || self.file_dev.zip(self.file_ino) == identity)
            && self.file_path.as_deref() == Some(path.to_string_lossy().as_ref())
    }
}

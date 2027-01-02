//! A training run produces an immutable UUID.xqhead. A small, atomically
//! published selector is the only state shared with the settings process.
use crate::head::Head;
use std::{
    fs::{self, File},
    io::Read,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock},
};

pub const SELECTOR: &str = ".active";
pub fn managed_name(name: &str) -> bool {
    let Some(id) = name.strip_suffix(".xqhead") else {
        return false;
    };
    id.len() == 36
        && id.bytes().enumerate().all(|(i, b)| {
            if matches!(i, 8 | 13 | 18 | 23) {
                b == b'-'
            } else {
                b.is_ascii_hexdigit()
            }
        })
}

pub fn active_name(path: &Path) -> Option<String> {
    if !path.symlink_metadata().ok()?.is_dir() {
        return None;
    }
    let selector = path.join(SELECTOR);
    let meta = selector.symlink_metadata().ok()?;
    if !meta.is_file() || meta.len() != 43 {
        return None;
    }
    let mut name = String::new();
    File::open(selector)
        .ok()?
        .take(44)
        .read_to_string(&mut name)
        .ok()?;
    managed_name(&name).then_some(name)
}

// The two compute queues share one choice per composition. Loading and
// checking files only happen on workers, never in InputMethodKit callbacks.
pub(crate) type CompositionModel = Arc<OnceLock<Option<Arc<Head>>>>;
#[derive(PartialEq)]
struct Identity {
    name: String,
    device: u64,
    inode: u64,
    bytes: u64,
    modified: (i64, i64),
    changed: (i64, i64),
}
struct Cached {
    id: Identity,
    head: Option<Arc<Head>>,
}
pub(crate) struct WritingModels {
    path: PathBuf,
    cached: Mutex<Option<Cached>>,
}
impl WritingModels {
    pub fn new(user: &Path) -> Self {
        Self {
            path: user.join("Training"),
            cached: Mutex::new(None),
        }
    }
    fn selected(&self) -> Option<Identity> {
        let name = active_name(&self.path)?;
        let meta = fs::symlink_metadata(self.path.join(&name)).ok()?;
        if !meta.is_file() {
            return None;
        }
        Some(Identity {
            name,
            device: meta.dev(),
            inode: meta.ino(),
            bytes: meta.len(),
            modified: (meta.mtime(), meta.mtime_nsec()),
            changed: (meta.ctime(), meta.ctime_nsec()),
        })
    }
    pub fn current(&self) -> Option<Arc<Head>> {
        let mut slot = self.cached.lock().ok()?;
        let Some(id) = self.selected() else {
            *slot = None;
            return None;
        };
        if let Some(cache) = slot.as_ref().filter(|v| v.id == id) {
            return cache.head.clone();
        }
        let head = Head::load(&self.path.join(&id.name)).ok().map(Arc::new);
        *slot = Some(Cached {
            id,
            head: head.clone(),
        });
        head
    }
}

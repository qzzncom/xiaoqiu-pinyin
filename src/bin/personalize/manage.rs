//! Settings-only operations on private writing models. Never interpret an
//! arbitrary file path as a managed ID, even when invoked outside the GUI.
use serde_json::{json, Value};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Write},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
};
use xiaoqiu::{
    head::Head,
    model::Scorer,
    writing::{active_name, managed_name, SELECTOR},
};

const INVALID: &str = "请选择训练目录中已有的个人模型";
const DENIED: &str = "无法读写个人模型目录，请检查目录和文件权限";

fn lock(dir: &Path) -> Result<File, String> {
    let dest = dir.join(".manage.lock");
    if dest.symlink_metadata().is_ok_and(|m| !m.is_file()) {
        return Err(DENIED.into());
    }
    let guard = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(dest)
        .map_err(|_| DENIED)?;
    guard.lock().map_err(|_| "暂时无法管理个人模型")?;
    Ok(guard)
}
fn list(dir: &Path) -> Result<Value, String> {
    let selected = active_name(dir);
    let mut active = None;
    let mut entries = vec![];
    for entry in fs::read_dir(dir).map_err(|_| DENIED)? {
        let entry = entry.map_err(|_| DENIED)?;
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if !managed_name(&name) {
            continue;
        }
        let Ok(m) = entry.path().symlink_metadata() else {
            continue;
        };
        if !m.is_file() {
            continue;
        }
        let valid = Head::load(&entry.path()).is_ok();
        if valid && selected.as_ref() == Some(&name) {
            active = Some(name.clone());
        }
        let record = json!({"file":name,"modified":m.mtime(),"bytes":m.len(),"valid":valid});
        entries.push(((m.mtime(), m.mtime_nsec(), name), record));
    }
    entries.sort_unstable_by(|a, b| b.0.cmp(&a.0));
    Ok(json!({"active":active,"models":entries.into_iter().map(|e|e.1).collect::<Vec<_>>()}))
}

fn disable(dir: &Path) -> Result<(), String> {
    match fs::remove_file(dir.join(SELECTOR)) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(_) => Err("无法关闭个人模型，请检查目录权限".into()),
    }
}

// Publish only after validation, so a failed switch leaves the old model on.
// Readers see the old name or the new one, never a partial selector.
fn publish(dir: &Path, name: &str) -> Result<(), String> {
    let temp = dir.join(format!(".active.{}.tmp", std::process::id()));
    let mut f = OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(&temp)
        .map_err(|_| DENIED)?;
    let written = f
        .write_all(name.as_bytes())
        .and_then(|_| f.sync_all())
        .and_then(|_| fs::rename(&temp, dir.join(SELECTOR)));
    if written.is_err() {
        let _ = fs::remove_file(&temp);
        return Err("保存启用状态失败，保留原来的设置".into());
    }
    Ok(())
}
fn verify(dir: &Path, name: &str) -> Result<PathBuf, String> {
    if !managed_name(name) {
        return Err(INVALID.into());
    }
    let path = dir.join(name);
    // Also match case exactly on case-insensitive volumes.
    if !path.symlink_metadata().is_ok_and(|m| m.is_file())
        || !fs::read_dir(dir)
            .map_err(|_| DENIED)?
            .flatten()
            .any(|e| e.file_name() == name)
    {
        return Err(INVALID.into());
    }
    Ok(path)
}
pub fn command(args: &[PathBuf]) -> Result<Value, String> {
    let opt = |i| args.get(i).and_then(|v: &PathBuf| v.to_str()).unwrap_or("");
    let op = opt(0);
    let shape = match op {
        "list" | "disable" => args.len() == 3,
        "enable" => args.len() == 7 && opt(3) == "--file" && opt(5) == "--resources",
        "delete" => args.len() == 5 && opt(3) == "--file",
        _ => false,
    };
    if !shape || opt(1) != "--dir" {
        return Err(INVALID.into());
    }
    let dir = &args[2];
    match dir.symlink_metadata() {
        Ok(m) if m.is_dir() => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound && matches!(op, "list" | "disable") => {
            return Ok(json!({"active":null,"models":[]}));
        }
        _ => return Err(DENIED.into()),
    }
    if op == "list" {
        return list(dir);
    }
    let _guard = lock(dir)?;
    match op {
        "disable" => disable(dir)?,
        "enable" => {
            let name = opt(4);
            let head = Head::load(&verify(dir, name)?)?;
            let model = Scorer::load(&args[6].join("model"), false)
                .map_err(|_| "无法加载小秋基础模型，已保留原设置")?;
            if head.chars.iter().any(|&c| !model.known(c)) {
                return Err("此模型与当前小秋不兼容，请重新训练".into());
            }
            publish(dir, name)?;
        }
        "delete" => {
            let name = opt(4);
            let path = verify(dir, name)?;
            // Remove the model first. If deletion fails its selection is
            // intact. A missing file always falls back to the base model.
            let selected = active_name(dir).as_deref() == Some(name);
            fs::remove_file(path).map_err(|_| "无法删除个人模型，请检查文件权限")?;
            if selected {
                disable(dir)?;
            }
        }
        _ => unreachable!(),
    }
    list(dir)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        os::unix::fs::symlink,
        time::{SystemTime, UNIX_EPOCH},
    };

    const FIRST: &str = "C8F7CD39-C928-4D3D-9A93-453BB1B9B6CC.xqhead";
    const OTHER: &str = "3E232309-416C-400D-A117-0E9222B0363D.xqhead";
    struct TestHome(PathBuf);
    impl TestHome {
        fn new() -> Self {
            let nonce = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let d = std::env::temp_dir().join(format!("xq-managed-{}-{nonce}", std::process::id()));
            fs::create_dir(&d).unwrap();
            Self(d)
        }
        fn delete(&self, name: &str) -> Result<Value, String> {
            command(&[
                "delete".into(),
                "--dir".into(),
                self.0.clone(),
                "--file".into(),
                name.into(),
            ])
        }
    }
    impl Drop for TestHome {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn corrupt_and_unselected_removal_preserve_active_choice() {
        let home = TestHome::new();
        let dir = &home.0;
        Head::fit_scaler(vec!['釉'], &[0.; xiaoqiu::head::WIDTH])
            .save(&dir.join(FIRST))
            .unwrap();
        publish(dir, FIRST).unwrap();
        fs::write(dir.join(OTHER), b"bad weights").unwrap();
        let trying = command(&[
            "enable".into(),
            "--dir".into(),
            dir.clone(),
            "--file".into(),
            OTHER.into(),
            "--resources".into(),
            dir.clone(),
        ]);
        assert!(trying.is_err());
        assert_eq!(list(dir).unwrap()["active"], FIRST);
        let state = home.delete(OTHER).unwrap();
        assert_eq!(state["active"], FIRST);
        assert_eq!(state["models"].as_array().unwrap().len(), 1);
        fs::write(dir.join(FIRST), b"truncated").unwrap();
        assert!(list(dir).unwrap()["active"].is_null());
        assert!(home.delete(FIRST).unwrap()["models"]
            .as_array()
            .unwrap()
            .is_empty());
        assert!(!dir.join(SELECTOR).exists());
    }
    #[test]
    fn cannot_manage_copies_or_links() {
        let home = TestHome::new();
        let dir = &home.0;
        let copy = dir.join("copy.xqhead");
        fs::write(&copy, b"untouched").unwrap();
        symlink(&copy, dir.join(FIRST)).unwrap();
        for name in [
            "copy.xqhead",
            FIRST,
            &format!("../{OTHER}"),
            copy.to_str().unwrap(),
        ] {
            assert!(home.delete(name).is_err());
        }
        assert_eq!(fs::read(&copy).unwrap(), b"untouched");
        assert!(list(dir).unwrap()["models"].as_array().unwrap().is_empty());
    }
}

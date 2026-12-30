// Exercise real key commits and the asynchronous review protocol, with no IMK client.
use serde_json::{json, Value};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::Ordering,
    thread::sleep,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use xiaoqiu::engine::{Runtime, Session};

const QUICK: i32 = 1;
const DEEP: i32 = 2;
const POLL: i32 = 3;
const APPLY: i32 = 4;
const UNDO: i32 = 5;
const REJECT: i32 = 6;
const READ: i32 = 7;
const RESOURCES: &str = "dist/小秋拼音输入法.app/Contents/Resources";
const ORIGINAL: &str = "我们一起去超市。我想去岳麓山看看。高铁票已经买好了。";
const CORRECTED: &str = "我们一起去长沙。我想去岳麓山看看。高铁票已经买好了。";

struct Profile(PathBuf);
impl Profile {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "xiaoqiu-review-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn qwen3(&self, enabled: bool) {
        fs::write(
            self.0.join("qwen3.json"),
            json!({"enabled": enabled}).to_string(),
        )
        .unwrap();
    }
}

impl Drop for Profile {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn compose(s: &mut Session, keys: &str, expected: &str) {
    let mut view = Value::Null;
    for ch in keys.chars() {
        view = s.key(0, &ch.to_string(), 0);
        assert_eq!(view["handled"], true, "{keys}");
    }
    let now = Instant::now();
    loop {
        sleep(Duration::from_millis(5));
        if let Some(v) = s.poll() {
            view = v;
        }
        if now.elapsed() >= Duration::from_millis(120) && view["items"][0] == expected {
            return;
        }
        assert!(
            now.elapsed() < Duration::from_secs(3),
            "{keys} expected {expected}, got {view}"
        );
    }
}

fn sentence(s: &mut Session, keys: &str, expected: &str) {
    compose(s, keys, expected);
    assert_eq!(s.key(47, ".", 0)["commit"], format!("{expected}。"));
}

fn check(s: &mut Session, mode: i32) -> Value {
    let now = Instant::now();
    assert_eq!(s.review(mode).unwrap()["started"], true);
    loop {
        if let Some(v) = s.review(POLL) {
            println!("review {mode} in {:?} {v}", now.elapsed());
            return v;
        }
        assert!(
            now.elapsed() < Duration::from_secs(25),
            "review {mode} timed out"
        );
        sleep(Duration::from_millis(10));
    }
}

fn buffer(s: &mut Session) -> String {
    s.review(READ).unwrap()["before"]
        .as_str()
        .unwrap()
        .to_owned()
}

fn warm_session(res: &Path, dir: &Profile) -> Session {
    assert!(!dir.0.join("qwen3.json").exists());
    let rt = Runtime::new(res, &dir.0).unwrap();
    let mut s = Session::new(rt.clone());
    for ch in "wjtbxqsx".chars() {
        s.key(0, &ch.to_string(), 0);
    }
    let now = Instant::now();
    while rt.ane.count.load(Ordering::Relaxed) == 0 || rt.gpu.count.load(Ordering::Relaxed) == 0 {
        sleep(Duration::from_millis(20));
        assert!(now.elapsed() < Duration::from_secs(60), "{}", rt.status());
    }
    s.reset(false);
    s
}

fn travel_passage(s: &mut Session) {
    s.reset(false);
    sentence(s, "wmyqqcs", "我们一起去超市");
    sentence(s, "wxqyuelushankk", "我想去岳麓山看看");
    sentence(s, "gtpyjmhl", "高铁票已经买好了");
    assert_eq!(buffer(s), ORIGINAL);
}

fn assert_deep(s: &mut Session, automatic: bool) {
    let deep = check(s, DEEP);
    assert_eq!(deep["before"], ORIGINAL);
    assert_eq!(deep["after"], CORRECTED);
    assert_eq!(
        deep["automatic"], automatic,
        "unexpected Qwen3 decision {deep}"
    );
    assert_eq!(buffer(s), ORIGINAL);
}

#[test]
#[ignore = "requires bundled Core ML models"]
fn cross_sentence_review() {
    let res = Path::new(RESOURCES);
    let dir = Profile::new();
    let mut s = warm_session(res, &dir);
    let before = "我明天要去长沙。我想买点牛奶和面包。";
    let after = "我明天要去超市。我想买点牛奶和面包。";
    sentence(&mut s, "wmtyqcs", "我明天要去长沙");
    assert_eq!(s.review(QUICK).unwrap()["started"], false);
    sentence(&mut s, "wxmdnnhmb", "我想买点牛奶和面包");
    let edit = check(&mut s, QUICK);
    assert_eq!(edit["automatic"], true);
    assert_eq!(edit["before"], before);
    assert_eq!(edit["after"], after);
    assert_eq!(buffer(&mut s), before);
    assert!(s.review(UNDO).is_none());
    assert_eq!(s.review(APPLY).unwrap()["before"], after);
    assert_eq!(buffer(&mut s), after);
    assert!(s.review(APPLY).is_none());
    assert_eq!(s.review(UNDO).unwrap()["before"], before);
    assert_eq!(buffer(&mut s), before);
    assert!(s.review(UNDO).is_none());
    assert_eq!(s.review(QUICK).unwrap()["started"], false);

    // The same initials are correct when followed by travel plans.
    s.reset(false);
    sentence(&mut s, "wmtyqcs", "我明天要去长沙");
    sentence(&mut s, "gtpyjmhl", "高铁票已经买好了");
    assert_eq!(check(&mut s, QUICK), json!({}));
    assert!(s.review(APPLY).is_none());
    assert_eq!(buffer(&mut s), "我明天要去长沙。高铁票已经买好了。");

    // The evidence for this direction is weaker. Fast review must not apply it.
    s.reset(false);
    sentence(&mut s, "wmyqqcs", "我们一起去超市");
    sentence(&mut s, "gtpyjmhl", "高铁票已经买好了");
    assert_eq!(check(&mut s, QUICK), json!({}));
    assert_eq!(buffer(&mut s), "我们一起去超市。高铁票已经买好了。");

    // Separate space commits must preserve the unmodified left context.
    s.reset(false);
    compose(&mut s, "wmt", "我明天");
    assert_eq!(s.key(49, " ", 0)["commit"], "我明天");
    sentence(&mut s, "yqcs", "要去长沙");
    sentence(&mut s, "wxmdnnhmb", "我想买点牛奶和面包");
    let edit = check(&mut s, QUICK);
    assert_eq!(edit["from"], "要去长沙");
    assert_eq!(edit["to"], "要去超市");
    assert_eq!(edit["after"], after);

    // Explicit selection, even of the current first choice, is authoritative.
    s.reset(false);
    compose(&mut s, "wmtyqcs", "我明天要去长沙");
    assert_eq!(s.select(0)["commit"], "我明天要去长沙");
    s.key(47, ".", 0);
    sentence(&mut s, "wxmdnnhmb", "我想买点牛奶和面包");
    assert_eq!(buffer(&mut s), before);
    for mode in [QUICK, DEEP] {
        assert_eq!(s.review(mode).unwrap()["started"], false);
    }

    // New composition invalidates both in-flight work and delivered proposals.
    s.reset(false);
    sentence(&mut s, "wmtyqcs", "我明天要去长沙");
    sentence(&mut s, "wxmdnnhmb", "我想买点牛奶和面包");
    assert_eq!(s.review(QUICK).unwrap()["started"], true);
    s.key(0, "n", 0);
    assert!(s.review(POLL).is_none());
    s.key(53, "", 0);
    assert_eq!(s.review(POLL), Some(json!({})));
    assert!(s.review(APPLY).is_none());
    assert_eq!(check(&mut s, QUICK)["after"], after);
    s.key(0, "n", 0);
    s.key(53, "", 0);
    assert!(s.review(APPLY).is_none());
    assert_eq!(buffer(&mut s), before);
    assert_eq!(check(&mut s, QUICK)["after"], after);
    assert_eq!(s.review(REJECT).unwrap()["before"], before);
    assert!(s.review(APPLY).is_none());
    assert_eq!(s.review(QUICK).unwrap()["started"], false);

    // The first sentence is outside the quick window. Only an actual semantic
    // score can mark a deep proposal automatic, even if Nova strongly agrees.
    assert!(
        res.join("rerank.py").is_file(),
        "rebuild the bundle with rerank.py"
    );
    travel_passage(&mut s);
    assert_eq!(check(&mut s, QUICK), json!({}));
    assert_deep(&mut s, false);
    // A fresh clone needs only the bundled model. If explicitly requested,
    // exercise the real optional MLX installation in the same isolated profile.
    let real_qwen = std::env::var_os("XIAOQIU_TEST_QWEN");
    if let Some(root) = &real_qwen {
        let root = Path::new(root).canonicalize().unwrap();
        assert!(root.join("venv/bin/python").is_file());
        assert!(root.join("model/model.safetensors").is_file());
        std::os::unix::fs::symlink(root, dir.0.join("Qwen3")).unwrap();
    }
    dir.qwen3(true);
    assert_deep(&mut s, real_qwen.is_some());
    assert_eq!(s.review(APPLY).unwrap()["before"], CORRECTED);
    assert_eq!(buffer(&mut s), CORRECTED);
    s.reset(false);
    assert!(buffer(&mut s).is_empty());
    assert!(s.review(UNDO).is_none());

    dir.qwen3(false);
    travel_passage(&mut s);
    assert_deep(&mut s, false);
}

#[test]
#[ignore = "requires bundled Core ML models and Python 3, uses a fake reranker"]
fn qwen3_default_off() {
    let dir = Profile::new();
    let python = std::process::Command::new("python3")
        .args(["-I", "-c", "import sys; print(sys.executable)"])
        .output()
        .unwrap();
    assert!(python.status.success());
    let qwen = dir.0.join("Qwen3");
    fs::create_dir_all(qwen.join("venv/bin")).unwrap();
    fs::create_dir_all(qwen.join("model")).unwrap();
    fs::write(qwen.join("model/model.safetensors"), b"mock").unwrap();
    std::os::unix::fs::symlink(
        String::from_utf8(python.stdout).unwrap().trim(),
        qwen.join("venv/bin/python"),
    )
    .unwrap();
    let res = dir.0.join("Resources");
    fs::create_dir(&res).unwrap();
    let bundle = Path::new(RESOURCES).canonicalize().unwrap();
    for name in ["dict.bin", "model"] {
        std::os::unix::fs::symlink(bundle.join(name), res.join(name)).unwrap();
    }
    // Mark entry into the script before reading stdin. No MLX import or model load.
    let marker = res.join("started");
    fs::write(
        res.join("rerank.py"),
        r#"from pathlib import Path
Path(__file__).with_name("started").touch()
import json, sys
print(json.dumps([[0, 5] for _ in json.loads(sys.stdin.readline())]))
"#,
    )
    .unwrap();
    let mut s = warm_session(&res, &dir);
    travel_passage(&mut s);
    assert_deep(&mut s, false);
    assert!(!marker.exists(), "rerank.py started without opt-in");

    // The positive control ensures that the script really can run.
    dir.qwen3(true);
    assert_deep(&mut s, true);
    assert!(marker.is_file(), "enabled review did not invoke rerank.py");
    fs::remove_file(&marker).unwrap();

    dir.qwen3(false);
    assert_deep(&mut s, false);
    assert!(!marker.exists(), "rerank.py started after disabling Qwen3");
}

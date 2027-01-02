//! Exercise the same companion process and live composition path as Settings.
//! All training data, context shortcuts and weights belong to a temporary user.
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    thread::sleep,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use xiaoqiu::engine::{Runtime, Session};

const RESOURCES: &str = "dist/小秋拼音输入法.app/Contents/Resources";
const HELPER: &str = env!("CARGO_BIN_EXE_personalize");
const FILE: &str = "267bfe85-c021-4c07-9c64-629128bd55bb.xqhead";

struct Profile(PathBuf);
impl Drop for Profile {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn run(command: &mut Command) {
    let output = command.output().unwrap();
    assert!(
        output.status.success(),
        "{command:?} failed: {} {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn candidates(session: &mut Session, shortcut: char, context: &str, spelling: &str) -> Vec<String> {
    session.reset(false);
    session.key(0, &shortcut.to_string(), 0);
    assert_eq!(session.key(49, " ", 0)["commit"], context);
    for c in spelling.chars() {
        assert_eq!(session.key(0, &c.to_string(), 0)["handled"], true);
    }
    wait_for_menu(session, spelling)
}

fn wait_for_menu(session: &mut Session, spelling: &str) -> Vec<String> {
    // A single syllable after a commit gets exactly one asynchronous ANE
    // prediction. Poll discards replies for the intermediate keystrokes.
    let start = Instant::now();
    loop {
        if let Some(mut view) = session.poll() {
            assert_eq!(view["raw"], spelling);
            return serde_json::from_value(view["items"].take()).unwrap();
        }
        assert!(start.elapsed() < Duration::from_secs(60), "{spelling}");
        sleep(Duration::from_millis(3));
    }
}

#[test]
#[ignore = "requires the bundled dictionary and Core ML models"]
fn activate_disable_delete_without_restarting() {
    let root = std::env::temp_dir().join(format!(
        "xiaoqiu-writing-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir(&root).unwrap();
    let profile = Profile(root);
    let training = profile.0.join("Training");
    fs::create_dir(&training).unwrap();
    // Use only the public project documentation. Keep the guide last so
    // the contexts below come from a separate document.
    let docs = [
        "README.md",
        "docs/PRIVACY.md",
        "docs/BUILD.md",
        "docs/QWEN3.md",
        "docs/GUIDE.md",
    ];
    let guide = fs::read_to_string(docs[4]).unwrap();
    let probes = [
        ("用单引号分隔", "yin", "音"),
        ("每一对都能单独开启，", "zhi", "支"),
        ("关闭某一对后，依赖它的选词", "ji", "记"),
        ("秒会扩大复", "he", "核"),
        ("秒会扩大", "fu", "复"),
        ("输入法菜单", "xuan", "选"),
        ("个人词条和已学", "xuan", "选"),
        ("从下一串拼音开始", "sheng", "生"),
        ("单音节保留原拼法的", "shou", "首"),
    ];
    // Commit identical contexts through real space-key selections in every
    // round. The shortcuts never supply any of the syllables under test.
    let cases: Vec<_> = probes
        .into_iter()
        .zip('a'..='z')
        .map(|((ctx, py, expected), shortcut)| {
            assert!(guide.contains(&format!("{ctx}{expected}")));
            (shortcut, ctx, py, expected)
        })
        .collect();
    let phrases: String = cases
        .iter()
        .map(|(c, ctx, ..)| format!("{c}\t{ctx}\n"))
        .collect();
    fs::write(profile.0.join("phrases.tsv"), phrases).unwrap();
    let rt = Runtime::new(Path::new(RESOURCES), &profile.0).unwrap();
    let mut session = Session::new(rt);
    session.set_learning(false);
    let snapshot = |s: &mut Session| {
        cases
            .iter()
            .map(|&(c, ctx, py, _)| candidates(s, c, ctx, py))
            .collect::<Vec<_>>()
    };
    let base = snapshot(&mut session);
    let head = training.join(FILE);
    run(Command::new(HELPER)
        .args(["train", "--resources", RESOURCES, "--out"])
        .arg(&head)
        .arg("--")
        .args(docs));
    assert_eq!(snapshot(&mut session), base, "training must not opt in");

    let enable = || {
        run(Command::new(HELPER)
            .args(["enable", "--dir"])
            .arg(&training)
            .args(["--file", FILE, "--resources", RESOURCES]))
    };
    enable();
    let personalized = snapshot(&mut session);
    // Check improvement in at least one actual five-candidate panel, without
    // tying correctness to a particular winning character on every Mac.
    let rank = |items: &[String], target: &str| items.iter().position(|s| s == target).unwrap_or(5);
    let i = (0..cases.len())
        .find(|&i| {
            let target = cases[i].3;
            rank(&personalized[i], target) < rank(&base[i], target)
        })
        .unwrap_or_else(|| panic!("no target promoted: {base:?} -> {personalized:?}"));
    let (c, ctx, py, _) = cases[i];
    println!("{ctx} {py} {:?} -> {:?}", base[i], personalized[i]);
    assert_eq!(candidates(&mut session, c, ctx, py), personalized[i]);
    run(Command::new(HELPER)
        .args(["disable", "--dir"])
        .arg(&training));
    assert!(head.is_file());
    // Editing an in-flight composition must preserve its original model.
    // Re-entering the same spelling in a new composition must drop the cache.
    session.key(51, "", 0);
    session.key(0, &py[py.len() - 1..], 0);
    assert_eq!(wait_for_menu(&mut session, py), personalized[i]);
    assert_eq!(candidates(&mut session, c, ctx, py), base[i]);
    assert_eq!(snapshot(&mut session), base);
    enable();
    assert_eq!(snapshot(&mut session), personalized);
    run(Command::new(HELPER)
        .args(["delete", "--dir"])
        .arg(&training)
        .args(["--file", FILE]));
    assert!(!head.exists());
    assert_eq!(snapshot(&mut session), base);
}

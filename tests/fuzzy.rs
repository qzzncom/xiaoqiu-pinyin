use serde_json::Value;
use std::{fs, path::PathBuf, sync::Arc};
use xiaoqiu::{
    dictionary,
    engine::{Runtime, Session},
};

struct Fixture(PathBuf);
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn setup() -> (Fixture, Arc<Runtime>) {
    let path = std::env::temp_dir().join(format!(
        "xiaoqiu-fuzzy-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    fs::create_dir(&path).unwrap();
    let dir = Fixture(path);
    let src = dir.0.join("dict.tsv");
    fs::write(
        &src,
        "zi\t字\t1100\nzhi\t知\t1200\nci\t次\t1100\nchi\t吃\t1200\n\
         si\t四\t1100\nshi\t是\t1200\nan\t安\t1100\nang\t昂\t1200\n\
         fen\t分\t1100\nfeng\t风\t1200\njin\t金\t1100\njing\t京\t1200\n\
         jian\t见\t1100\njiang\t江\t1200\nguan\t关\t1100\nguang\t光\t1200\n\
         san\t三\t1100\nshang\t上\t1200\nhai\t海\t1200\nzhuang\t庄\t1200\n\
         shang hai\t上海\t5000\nni hao\t你好\t5000\n",
    )
    .unwrap();
    dictionary::build(&src, &dir.0.join("dict.bin")).unwrap();
    let rt = Runtime::new(&dir.0, &dir.0).unwrap();
    (dir, rt)
}

fn type_keys(s: &mut Session, raw: &str) -> Value {
    let mut out = Value::Null;
    for ch in raw.chars() {
        out = s.key(0, &ch.to_string(), 0);
    }
    assert_eq!(out["raw"], raw);
    assert_eq!(out["commit"], "");
    out
}

fn has(s: &mut Session, mask: u32, raw: &str, word: &str) -> bool {
    s.reset(false);
    s.set_fuzzy(mask);
    let out = type_keys(s, raw);
    out["items"].as_array().unwrap().iter().any(|w| w == word)
}

#[test]
fn both_directions_are_independent() {
    let (_dir, rt) = setup();
    let mut s = Session::new(rt);
    for (mask, a, b, left, right) in [
        (1, "zi", "zhi", "字", "知"),
        (2, "ci", "chi", "次", "吃"),
        (4, "si", "shi", "四", "是"),
        (8, "an", "ang", "安", "昂"),
        (16, "fen", "feng", "分", "风"),
        (32, "jin", "jing", "金", "京"),
        (64, "jian", "jiang", "见", "江"),
        (128, "guan", "guang", "关", "光"),
    ] {
        for (raw, exact, other) in [(a, left, right), (b, right, left)] {
            for mode in [0, mask, 255 ^ mask, 255] {
                assert!(has(&mut s, mode, raw, exact));
                assert_eq!(
                    has(&mut s, mode, raw, other),
                    mode & mask != 0,
                    "{raw} -> {other}, mask {mode}"
                );
            }
        }
    }
}

#[test]
fn combined_rules_respect_syllable_boundaries() {
    let (_dir, rt) = setup();
    let mut s = Session::new(rt);
    for mode in [0, 4, 8, 4 | 8, 255] {
        let combined = mode & (4 | 8) == (4 | 8);
        assert_eq!(has(&mut s, mode, "sanhai", "上海"), combined);
        assert_eq!(has(&mut s, mode, "san'hai", "上海"), combined);
        assert!(!has(&mut s, mode, "s'an'hai", "上海"));
        assert!(has(&mut s, mode, "nh", "你好"));
        assert!(!has(&mut s, mode, "zi", "次"));
    }
    assert!(has(&mut s, 1, "zuang", "庄"));
    assert_eq!(s.key(36, "\n", 0)["commit"], "zuang");
}

#[test]
fn partial_selection_consumes_typed_bytes_and_respects_switches() {
    let (_dir, rt) = setup();
    let mut s = Session::new(rt.clone());
    let mut other = Session::new(rt);
    s.set_fuzzy(1 | 4);
    other.set_fuzzy(32);
    for (raw, expected) in [("zuanghai", "庄"), ("sihai", "是")] {
        let out = type_keys(&mut s, raw);
        let slot = out["items"]
            .as_array()
            .unwrap()
            .iter()
            .position(|w| w == expected)
            .unwrap();
        let picked = s.select(slot);
        assert_eq!(picked["commit"], expected);
        assert_eq!(picked["raw"], "hai");
        s.reset(false);
    }
    let strict = type_keys(&mut other, "si");
    assert!(!strict["items"]
        .as_array()
        .unwrap()
        .iter()
        .any(|w| w == "是"));
    assert!(!has(&mut s, 0, "si", "是"));
}

#[test]
fn overlay_and_saved_choices_follow_only_their_required_pairs() {
    let (dir, rt) = setup();
    let staged = dir.0.join("rows.tsv");
    fs::write(
        &staged,
        "shang hai\t上亥\t99000\tpersonal\nshi\t诗\t1100\textra\n",
    )
    .unwrap();
    dictionary::build_overlay(&staged, &dir.0.join("lexicon.bin")).unwrap();
    let mut s = Session::new(rt);
    assert!(!has(&mut s, 8, "sanhai", "上亥"));
    assert!(has(&mut s, 4 | 8, "sanhai", "上亥"));
    assert!(has(&mut s, 4, "si", "诗"));
    assert!(!has(&mut s, 8, "si", "诗"));

    // Simulate a previous launch. Only the switches involved in this choice
    // belong in its tag. Ordinary choices from earlier versions stay visible.
    fs::write(dir.0.join("selected.tsv"), "si\t是\tfuzzy=4\nsi\t肆\n").unwrap();
    let mut fresh = Session::new(Runtime::new(&dir.0, &dir.0).unwrap());
    fresh.set_fuzzy(32);
    assert_eq!(type_keys(&mut fresh, "si")["items"][0], "肆");
    fresh.reset(false);
    fresh.set_fuzzy(4 | 32);
    assert_eq!(type_keys(&mut fresh, "si")["items"][0], "是");
}

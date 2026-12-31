// No models or user data. Swift checks the document before confirming the
// final range; these tests exercise what the engine sees on either side.
use std::{fs, path::PathBuf};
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

fn setup() -> (Fixture, Session) {
    let path = std::env::temp_dir().join(format!(
        "xiaoqiu-learning-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    fs::create_dir(&path).unwrap();
    let dir = Fixture(path);
    let src = dir.0.join("dict.tsv");
    fs::write(
        &src,
        "hua\t话\t9000\nhua\t花\t8000\nhua\t滑\t7000\nhua\t画\t6000\nhua\t划\t5000\nhua\t桦\t10\n\
         shu\t书\t9000\nshu\t数\t8000\nshu\t树\t10\nhua shu\t桦树\t9000\n\
         shi\t是\t9000\nshi\t时\t8000\nshi\t柿\t10\nzi\t子\t8000\n\
         shi zi\t狮子\t9000\nshi zi\t石子\t8000\nshi zi\t柿子\t10\nshi zi shu\t柿子树\t9000\n\
         chong\t冲\t9000\nchong\t虫\t8000\nchong\t重\t10\nzhong\t中\t9000\nzhong\t众\t8000\n\
         zhong\t重\t10\nqing\t庆\t8000\nchong qing\t重庆\t9000\n",
    )
    .unwrap();
    dictionary::build(&src, &dir.0.join("dict.bin")).unwrap();
    let rt = Runtime::new(&dir.0, &dir.0).unwrap();
    (dir, Session::new(rt))
}

fn type_keys(s: &mut Session, raw: &str) -> Vec<String> {
    s.reset(false);
    let mut result = serde_json::Value::Null;
    for ch in raw.chars() {
        result = s.key(0, &ch.to_string(), 0);
    }
    serde_json::from_value(result["items"].take()).unwrap()
}

fn commit(s: &mut Session, raw: &str, word: &str) -> u64 {
    assert_eq!(type_keys(s, raw)[0], word);
    let result = s.key(49, " ", 0);
    assert_eq!(result["commit"], word);
    result["learningToken"].as_u64().unwrap()
}

#[test]
fn promote_once_per_commit_and_honor_the_switch() {
    let (_dir, mut s) = setup();
    let original = type_keys(&mut s, "hua");
    assert!(!original.iter().any(|word| word == "桦"));
    for rank in [1, 0] {
        let token = commit(&mut s, "huashu", "桦树");
        assert_eq!(s.key(51, "", 0)["handled"], false);
        assert!(s.learn_retained(token, 0, 1));
        assert!(!s.learn_retained(token, 0, 1));
        let choices = type_keys(&mut s, "hua");
        assert_eq!(choices[rank], "桦");
        assert_eq!(choices.iter().filter(|word| *word == "桦").count(), 1);
    }
    s.set_learning(false);
    assert_eq!(type_keys(&mut s, "hua"), original);
    assert_eq!(s.select(1)["commit"], "花");
    s.set_learning(true);
    assert_eq!(type_keys(&mut s, "hua")[0], "桦");
    // A deliberate choice can override the inference.
    assert_eq!(s.select(1)["commit"], "话");
    assert_eq!(type_keys(&mut s, "hua")[0], "话");
}

#[test]
fn keep_suffix_after_forward_delete_and_use_the_correct_reading() {
    let (_dir, mut s) = setup();
    type_keys(&mut s, "hua'shu");
    let out = s.select(0);
    assert_eq!(out["commit"], "桦树");
    let token = out["learningToken"].as_u64().unwrap();
    for key in [123, 123, 117] {
        assert_eq!(s.key(key, "", 0)["handled"], false);
    }
    assert!(s.learn_retained(token, 1, 1));
    assert_eq!(type_keys(&mut s, "shu")[1], "树");

    let other_reading = type_keys(&mut s, "zhong");
    let token = commit(&mut s, "chongqing", "重庆");
    s.key(51, "", 0);
    assert!(s.learn_retained(token, 0, 1));
    assert_eq!(type_keys(&mut s, "chong")[1], "重");
    assert_eq!(type_keys(&mut s, "zhong"), other_reading);
}

#[test]
fn three_characters_only_teach_the_final_retained_range() {
    let (_dir, mut s) = setup();
    let original = type_keys(&mut s, "shizi");
    let token = commit(&mut s, "shizishu", "柿子树");
    s.key(51, "", 0);
    s.key(51, "", 0);
    assert!(s.learn_retained(token, 0, 1));
    assert_eq!(type_keys(&mut s, "shi")[1], "柿");
    assert_eq!(type_keys(&mut s, "shizi"), original);
    let token = commit(&mut s, "shizishu", "柿子树");
    s.key(51, "", 0);
    assert!(s.learn_retained(token, 0, 2));
    assert_eq!(type_keys(&mut s, "shizi")[1], "柿子");
    let token = commit(&mut s, "shi'zi'shu", "柿子树");
    s.key(51, "", 0);
    assert!(s.learn_retained(token, 0, 2));
    assert_eq!(type_keys(&mut s, "shi'zi")[1], "柿子");
    assert_eq!(type_keys(&mut s, "shizi")[1], "柿子");
}

#[test]
fn deleting_everything_or_disabling_learning_discards_pending_edits() {
    let (_dir, mut s) = setup();
    let original = type_keys(&mut s, "hua");
    let token = commit(&mut s, "huashu", "桦树");
    s.key(51, "", 0);
    s.key(51, "", 0);
    assert!(!s.learn_retained(token, 0, 0));

    let token = commit(&mut s, "huashu", "桦树");
    s.key(51, "", 0);
    s.set_learning(false);
    assert!(!s.learn_retained(token, 0, 1));
    s.set_learning(true);
    assert_eq!(type_keys(&mut s, "hua"), original);
}

#[test]
fn stale_tokens_and_a_clear_cannot_restore_history() {
    let (dir, mut s) = setup();
    let before = type_keys(&mut s, "hua");
    let old = commit(&mut s, "huashu", "桦树");
    let token = commit(&mut s, "huashu", "桦树");
    s.key(51, "", 0);
    assert!(!s.learn_retained(old, 0, 1));
    // The standalone settings app increments the clear epoch.
    fs::write(dir.0.join(".learning.lock"), [0]).unwrap();
    assert!(!s.learn_retained(token, 0, 1));
    assert_eq!(type_keys(&mut s, "hua"), before);
    let token = commit(&mut s, "huashu", "桦树");
    assert!(!s.learn_retained(token, 0, 1)); // no deletion
    assert_eq!(type_keys(&mut s, "hua"), before);
}

#[test]
fn saved_hints_survive_relaunch_and_respect_fuzzy_pairs() {
    let (dir, _) = setup();
    fs::write(
        dir.0.join("selected.tsv"),
        "hua\t桦\tlearn=1\nshu\t树\tlearn=2\nsi\t柿\tfuzzy=4\tlearn=3\n",
    )
    .unwrap();
    let mut s = Session::new(Runtime::new(&dir.0, &dir.0).unwrap());
    assert_eq!(type_keys(&mut s, "hua")[1], "桦");
    assert_eq!(type_keys(&mut s, "shu")[0], "树");
    assert!(!type_keys(&mut s, "si").iter().any(|w| w == "柿"));
    s.reset(false);
    s.set_fuzzy(4);
    assert_eq!(type_keys(&mut s, "si")[0], "柿");
}

#[test]
fn explicit_word_is_learned_unless_used_only_to_keep_a_character() {
    let (dir, mut s) = setup();
    let original = type_keys(&mut s, "shizi");
    let slot = original.iter().position(|item| item == "柿子").unwrap();
    let token = s.select(slot)["learningToken"].as_u64().unwrap();
    s.key(51, "", 0);
    assert!(s.learn_retained(token, 0, 1));
    assert_eq!(type_keys(&mut s, "shizi"), original);
    let second = s.select(slot)["learningToken"].as_u64().unwrap();
    s.finish_learning(second);
    assert_eq!(type_keys(&mut s, "shizi")[0], "柿子");
    let file = dir.0.join("selected.tsv");
    for _ in 0..100 {
        let history = fs::read_to_string(&file).unwrap_or_default();
        if history.contains("shi\t柿\tlearn=1\n") && history.contains("shizi\t柿子\n") {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    panic!("no persisted history");
}

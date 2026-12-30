// All inputs are local fixtures. No profile data or models are needed.
use std::{fs, path::PathBuf, time::SystemTime};
use xiaoqiu::{
    dictionary::{build, build_overlay, Dictionary},
    engine::{Runtime, Session},
};

struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "xq-test-{:?}-{}-{}",
            std::thread::current().id(),
            std::process::id(),
            SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&path).unwrap();
        let file = path.join("base.tsv");
        fs::write(&file,"wo\t我\t50000\nchao\t超\t5000\nshi\t市\t5000\nchao shi\t超市\t10000\nxi\t西\t5000\nan\t安\t5000\nxian\t先\t5000\n").unwrap();
        build(&file, &path.join("dict.bin")).unwrap();
        Self(path)
    }
    fn publish(&self, data: &str) {
        let input = self.0.join("staged.tsv");
        fs::write(&input, data).unwrap();
        let stage = self.0.join("staged.bin");
        build_overlay(&input, &stage).unwrap();
        fs::rename(stage, self.0.join("lexicon.bin")).unwrap();
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn type_keys(s: &mut Session, raw: &str) -> Vec<String> {
    s.reset(false);
    let mut view = serde_json::Value::Null;
    for ch in raw.chars() {
        view = s.key(0, &ch.to_string(), 0);
    }
    view["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|w| w.as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn live_import_replace_disable_and_edit() {
    let dir = Temp::new();
    let rt = Runtime::new(&dir.0, &dir.0).unwrap();
    let mut s = Session::new(rt);
    assert_eq!(type_keys(&mut s, "cs")[0], "超市");
    dir.publish("chao shi\t潮诗\t900\textra\nchao shi\t炒狮\t1000\textra\nxi'an\t惜安\t800\tpersonal\nzzt\tXQ Toolkit 3.0\t1000\tpersonal\n");
    for raw in ["chaoshi", "cs"] {
        let choices = type_keys(&mut s, raw);
        assert_eq!(choices[..3], ["超市", "炒狮", "潮诗"]);
    }
    assert_eq!(type_keys(&mut s, "zzt")[0], "XQ Toolkit 3.0");
    for raw in ["xian", "xi'an", "xa"] {
        assert_eq!(type_keys(&mut s, raw)[0], "惜安");
    }
    // Editing the TSV by hand must not disable third-party dictionaries.
    let manual = dir.0.join("phrases.tsv");
    fs::write(&manual, "zzt\t手动的新词\t200\n").unwrap();
    let later = fs::metadata(dir.0.join("lexicon.bin"))
        .unwrap()
        .modified()
        .unwrap()
        + std::time::Duration::from_secs(1);
    fs::File::open(&manual)
        .unwrap()
        .set_modified(later)
        .unwrap();
    let choices = type_keys(&mut s, "zzt");
    assert_eq!(choices, ["手动的新词"]);
    assert!(type_keys(&mut s, "cs").contains(&"炒狮".to_owned()));
    fs::remove_file(manual).unwrap();
    dir.publish("chao shi\t朝时\t5000\tpersonal\n");
    let choices = type_keys(&mut s, "chaoshi");
    assert_eq!(choices[0], "朝时");
    assert!(!choices.contains(&"炒狮".to_owned()));
    dir.publish("");
    assert_eq!(type_keys(&mut s, "cs")[0], "超市");
    assert!(!type_keys(&mut s, "cs").contains(&"朝时".to_owned()));
}

#[test]
fn contextual_matching_and_index_validation() {
    let dir = Temp::new();
    let dict = Dictionary::load(&dir.0.join("dict.bin")).unwrap();
    let file = dir.0.join("lexicon.bin");
    dir.publish("chao shi\t潮诗\t100000\textra\nchao shi\t潮诗\t50000\textra\ncs\tCustom\t500000\tpersonal\n");
    assert!(dict.install_overlay(&file, true));
    assert_eq!(
        dict.shortcuts("cs"),
        (vec!["Custom".into()], vec!["潮诗".into()])
    );
    for raw in ["wochaoshi", "wochao's"] {
        let decoded = xiaoqiu::decoder::decode(&dict, raw);
        assert_eq!(decoded.full[0].text, "我潮诗");
    }
    let mut b = fs::read(&file).unwrap();
    let count = u32::from_le_bytes(b[4..8].try_into().unwrap()) as usize;
    for i in 0..count {
        b[16 + i * 8..20 + i * 8].fill(255);
    }
    let staged = dir.0.join("staged.bin");
    fs::write(&staged, &b).unwrap();
    fs::rename(&staged, &file).unwrap();
    assert!(dict.install_overlay(&file, true));
    assert_eq!(dict.shortcuts("cs"), (vec![], vec![]));
    fs::write(&staged, &b[..15]).unwrap();
    fs::rename(&staged, &file).unwrap();
    assert!(!dict.install_overlay(&file, true));
    assert_eq!(dict.shortcuts("cs"), (vec![], vec![]));
}

#[test]
fn hand_edited_large_file_and_weight_order() {
    let dir = Temp::new();
    let mut tsv = String::from("zzx\t旧词\t50\n");
    for i in 0..24000 {
        tsv.push_str(&format!("other\t短语{i}\t100\n"));
    }
    tsv.push_str("zzx\t新词\t2000");
    fs::write(dir.0.join("phrases.tsv"), tsv).unwrap();
    let mut s = Session::new(Runtime::new(&dir.0, &dir.0).unwrap());
    let start = std::time::Instant::now();
    loop {
        let list = type_keys(&mut s, "zzx");
        if list.starts_with(&["新词".into(), "旧词".into()]) {
            break;
        }
        assert!(start.elapsed() < std::time::Duration::from_secs(5));
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

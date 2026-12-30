// Local app-bundle tests. Use an isolated profile, never the user's dictionary.
use std::{
    path::Path,
    sync::atomic::Ordering,
    thread,
    time::{Duration, Instant},
};
use xiaoqiu::{
    dictionary::Dictionary,
    engine::{Runtime, Session},
};
fn type_keys(session: &mut Session, raw: &str) -> serde_json::Value {
    let mut result = serde_json::Value::Null;
    for c in raw.chars() {
        result = session.key(0, &c.to_string(), 0);
        assert_eq!(result["handled"], true);
    }
    result
}
const RES: &str = "dist/小秋拼音输入法.app/Contents/Resources";
#[test]
#[ignore = "requires scripts/build.sh"]
fn segmentation() {
    let d = Dictionary::load(&Path::new(RES).join("dict.bin")).unwrap();
    assert!(d.len() > 1_000_000);
    for (key, expected) in [
        ("nihao", "ni hao"),
        ("xi'an", "xi an"),
        ("xian", "xian"),
        ("nvhai", "nv hai"),
        ("wjtbxqsx", "w j t b x q s x"),
        ("jttqzh", "j t t q z h"),
        ("wjtbxiangqushangxue", "w j t b xiang qu shang xue"),
    ] {
        assert_eq!(
            d.split(key)[0]
                .units
                .iter()
                .map(|u| u.py.as_str())
                .collect::<Vec<_>>()
                .join(" "),
            expected
        );
    }
}
#[test]
#[ignore = "requires bundled models and Apple Silicon"]
fn live_keyboard() {
    let profile = std::env::temp_dir().join(format!(
        "xiaoqiu-keyboard-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let rt = Runtime::new(Path::new(RES), &profile).unwrap();
    let mut s = Session::new(rt.clone());
    let first = type_keys(&mut s, "nihao");
    assert_eq!(first["items"][0], "你好");
    assert_eq!(s.key(49, " ", 0)["commit"], "你好");
    s.reset(false);
    type_keys(&mut s, "nihhao");
    s.key(123, "", 0);
    s.key(123, "", 0);
    assert_eq!(s.key(51, "", 0)["raw"], "nihao");
    assert_eq!(s.key(0, ",", 0)["commit"], "你好，");
    s.reset(false);
    type_keys(&mut s, "rust");
    assert_eq!(s.key(36, "\n", 0)["commit"], "rust");
    type_keys(&mut s, "wo");
    assert_eq!(s.key(24, "=", 0)["page"], 1);
    assert_eq!(s.key(27, "-", 0)["page"], 0);
    assert_eq!(s.key(53, "", 0)["raw"], "");
    assert_eq!(s.key(1000, "", 0)["ascii"], true);
    assert_eq!(s.key(0, "a", 0)["handled"], false);
    s.key(1000, "", 0);
    type_keys(&mut s, "wjtbxqsx");
    let warm = Instant::now();
    while rt.ane.count.load(Ordering::Relaxed) == 0 || rt.gpu.count.load(Ordering::Relaxed) == 0 {
        thread::sleep(Duration::from_millis(25));
        s.poll();
        assert!(warm.elapsed() < Duration::from_secs(60), "{}", rt.status());
    }
    println!("{} ; ready {:?}", rt.status(), warm.elapsed());
    for (key, expected) in [
        ("nihao", "你好"),
        ("xi'an", "西安"),
        ("nvhai", "女孩"),
        ("chongqing", "重庆"),
        ("wjtbxqsx", "我今天不想去上学"),
        ("wjtbxqsb", "我今天不想去上班"),
        ("wjtbxiangqushangxue", "我今天不想去上学"),
        ("wmjtyqqcf", "我们今天一起去吃饭"),
        ("jttqhh", "今天天气很好"),
        ("wojintianbuxiangqushangxue", "我今天不想去上学"),
        ("xiaoqiupinyinshurufa", "小秋拼音输入法"),
        ("woxiangqubeijing", "我想去北京"),
        ("zhonghuarenmingongheguo", "中华人民共和国"),
    ] {
        s.reset(false);
        let now = Instant::now();
        type_keys(&mut s, key);
        let input = now.elapsed();
        for _ in 0..40 {
            thread::sleep(Duration::from_millis(4));
            s.poll();
        }
        let actual = s.key(49, " ", 0);
        println!(
            "{key} -> {} ({input:?} for {} synchronous key calls)",
            actual["commit"],
            key.len()
        );
        assert_eq!(actual["commit"], expected);
    }
    // Each bit corresponds to a single switch on the macOS panel. Test the
    // packaged dictionary as well as the ordering after asynchronous scoring.
    for (mask, key, expected) in [
        (1, "zongguo", "中国"),
        (2, "cifan", "吃饭"),
        (4, "sijie", "世界"),
        (8, "shanhai", "上海"),
        (16, "xueshen", "学生"),
        (32, "beijin", "北京"),
        (64, "xianxin", "相信"),
        (128, "guanzhou", "广州"),
        (2 | 4 | 8, "woxiangqusanhaicifan", "我想去上海吃饭"),
        (255, "wjtbxqsx", "我今天不想去上学"),
    ] {
        s.reset(false);
        s.set_fuzzy(mask);
        let out = type_keys(&mut s, key);
        if mask.is_power_of_two() {
            assert_eq!(out["items"][0], expected, "{key}");
        }
        for _ in 0..40 {
            thread::sleep(Duration::from_millis(4));
            s.poll();
        }
        assert_eq!(s.key(49, " ", 0)["commit"], expected, "{key}");
    }
    s.reset(false);
    s.set_fuzzy(0);
    // Discard in-flight completions after cancel, even on fast retyping.
    s.reset(false);
    type_keys(&mut s, "wjtbxqsx");
    s.key(53, "", 0);
    type_keys(&mut s, "hao");
    thread::sleep(Duration::from_millis(75));
    s.poll();
    assert_eq!(s.key(49, " ", 0)["commit"], "好");
    s.reset(false);
    let c = type_keys(&mut s, "nihao");
    let i = c["items"]
        .as_array()
        .unwrap()
        .iter()
        .position(|x| x == "你")
        .unwrap();
    let selected = s.select(i);
    assert_eq!(selected["raw"], "hao");
    assert_eq!(selected["commit"], "你");
    s.reset(false);
    let t = type_keys(&mut s, "wo");
    let other = t["items"][1].clone();
    s.select(1);
    s.reset(false);
    assert_eq!(type_keys(&mut s, "wo")["items"][0], other);
    std::fs::write(profile.join("phrases.tsv"), "xqtest\t小秋测试\n").unwrap();
    s.reset(false);
    type_keys(&mut s, "xqtest");
    thread::sleep(Duration::from_millis(50));
    s.poll();
    assert_eq!(s.key(49, " ", 0)["commit"], "小秋测试");
    drop(s);
    drop(rt);
    std::fs::remove_dir_all(&profile).unwrap();
}

use super::*;
use std::time::{SystemTime, UNIX_EPOCH};
struct Profile(PathBuf);
impl Profile {
    fn new() -> Self {
        let p = std::env::temp_dir().join(format!(
            "xq-lex-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&p).unwrap();
        Self(p)
    }
    fn cmd(&self, r: Value) -> Value {
        handle(&self.0, r).unwrap()
    }
    fn load(&self, id: &str, f: &Path, policy: &str) -> Value {
        let check = self.cmd(json!({"op":"preview","id":id,"path":f}));
        self.cmd(json!({"op":"import","id":id,"path":f,"policy":policy,"token":check["token"]}))
    }
}
impl Drop for Profile {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn personal_and_history_roundtrip() {
    let p = Profile::new();
    let original = "# 备注\nabc\t原来的短语\n";
    fs::write(p.0.join("phrases.tsv"), original).unwrap();
    fs::write(p.0.join("selected.tsv"), "shiyan\t誓言\nshiyan\t实验\n").unwrap();
    let src = p.0.join("input.tsv");
    fs::write(&src,"abc\t原来的短语\t50\nabc\t同码词\t10\nabc\t同码词\t20\nni hao\t你好\t7000\nxi'an\t西安\t300\nzz\tMy Project, 2.0\t110\n9\t不合法\n").unwrap();
    let preview = p.cmd(json!({"op":"preview","path":src}));
    assert_eq!(preview["duplicates"], 1);
    assert_eq!(preview["conflicts"], 1);
    assert_eq!(preview["skipped"], 1);
    assert!(!p.0.join("lexicon.bin").exists());
    let result = p.load("personal", &src, "higher");
    assert_eq!(result["added"], 4);
    assert_eq!(result["updated"], 0);
    assert_eq!(
        fs::read_to_string(p.0.join("phrases.previous.tsv")).unwrap(),
        original
    );
    let page = p.cmd(json!({"op":"list","q":"abc"}));
    assert_eq!(page["total"], 2);
    assert_eq!(page["rows"][0]["freq"], 1000);
    assert_eq!(page["rows"][1]["freq"], 20);
    assert_eq!(p.load("personal", &src, "replace")["updated"], 1);
    let export = p.0.join("output.tsv");
    assert_eq!(
        p.cmd(json!({"op":"export","id":"personal","path":export}))["count"],
        5
    );
    let dest = Profile::new();
    assert_eq!(dest.load("personal", &export, "keep")["added"], 5);
    assert_eq!(
        p.cmd(json!({"op":"list"}))["rows"],
        dest.cmd(json!({"op":"list"}))["rows"]
    );
    assert_eq!(dest.load("personal", &export, "keep")["added"], 0);
    assert!(handle(&p.0, json!({"op":"remove","id":"personal"})).is_err());
    assert!(handle(&p.0, json!({"op":"export","path":p.0.join("selected.tsv")})).is_err());
    assert!(handle(&p.0, json!({"op":"put","id":"selected"})).is_err());
    assert_eq!(
        p.cmd(json!({"op":"export","id":"selected","path":export}))["count"],
        2
    );
    assert_eq!(dest.load("personal", &export, "higher")["added"], 2);
    assert_eq!(
        dest.cmd(json!({"op":"list","q":"shiyan"}))["rows"][0]["word"],
        "誓言"
    );
}

#[test]
fn preview_changes_and_bad_files_are_non_destructive() {
    let p = Profile::new();
    let src = p.0.join("input.txt");
    fs::write(&src, "qiu tian\t秋天\n").unwrap();
    let preview = p.cmd(json!({"op":"preview","path":src}));
    let request = json!({"op":"import","path":src,"token":preview["token"],"policy":"higher"});
    fs::write(&src, "chun tian\t春天\n").unwrap();
    assert!(handle(&p.0, request.clone()).is_err());
    fs::write(&src, "qiu tian\t秋天\n").unwrap();
    let item = json!({"py":"xiao qiu","word":"小秋","freq":888});
    p.cmd(json!({"op":"put","row":item}));
    assert!(handle(&p.0, request).is_err());
    assert!(handle(&p.0, json!({"op":"put","row":item})).is_err());
    let before = fs::read(p.0.join("lexicon.bin")).unwrap();
    let bad = p.0.join("truncated.scel");
    fs::write(&bad, [0x40u8, 0x15, 0, 0, 0x44, 0x43, 0x53, 1]).unwrap();
    assert!(handle(&p.0, json!({"op":"preview","path":bad})).is_err());
    assert_eq!(fs::read(p.0.join("lexicon.bin")).unwrap(), before);
    let edited = json!({"py":"xq","word":"小秋工具","freq":1200});
    p.cmd(json!({"op":"put","row":edited,"old":item}));
    assert!(handle(&p.0, json!({"op":"delete","rows":[item]})).is_err());
    p.cmd(json!({"op":"delete","rows":[edited]}));
    assert_eq!(p.cmd(json!({"op":"list"}))["total"], 0);
}

#[test]
fn packs_and_compact_spellings() {
    let p = Profile::new();
    let src = p.0.join("input.tsv");
    fs::write(&src, "xiao qiu\t小秋\t80\nnihao\t你好\t1000\n").unwrap();
    let id = p.load("new", &src, "higher")["id"].clone();
    assert_eq!(store::syllables("nihao", 2), "ni hao");
    assert_eq!(store::syllables("xq", 2), "xq");
    let input = p.0.join("base.tsv");
    fs::write(&input, "ni\t你\t1\nhao\t好\t1\n").unwrap();
    let base = p.0.join("base.bin");
    xiaoqiu::dictionary::build(&input, &base).unwrap();
    let d = xiaoqiu::dictionary::Dictionary::load(&base).unwrap();
    let file = p.0.join("lexicon.bin");
    for enabled in [true, false, true] {
        p.cmd(json!({"op":"toggle","id":id,"enabled":enabled}));
        assert!(d.install_overlay(&file, true));
        for k in ["nihao", "nh", "xq", "xiaoqiu"] {
            assert_eq!(!d.shortcuts(k).1.is_empty(), enabled);
        }
    }
    p.cmd(json!({"op":"remove","id":id}));
    assert!(d.install_overlay(&file, true));
    assert!(d.shortcuts("nh").1.is_empty());
}

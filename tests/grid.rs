// Synthetic candidates make the rank, final partial row and page boundaries
// deterministic. Automatic learning is confined to the test directory.
use std::{fs, path::PathBuf, time::SystemTime};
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
        "xiaoqiu-grid-{:?}-{}-{}",
        std::thread::current().id(),
        std::process::id(),
        SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir(&path).unwrap();
    let mut rows = String::from("hao\t好\t100\n");
    for i in 0..32 {
        rows.push_str(&format!(
            "shi\t{}\t{}\n",
            char::from_u32(0x4e00 + i).unwrap(),
            1000 - i
        ));
    }
    let src = path.join("dict.tsv");
    fs::write(&src, rows).unwrap();
    dictionary::build(&src, &path.join("dict.bin")).unwrap();
    let rt = Runtime::new(&path, &path).unwrap();
    (Fixture(path), Session::new(rt))
}
fn grid(s: &mut Session) -> serde_json::Value {
    s.reset(false);
    for c in ["s", "h", "i"] {
        s.key(0, c, 0);
    }
    let v = s.key(125, "", 0);
    assert_eq!(v["items"].as_array().unwrap().len(), 25);
    assert_eq!(v["expanded"], true);
    assert_eq!(v["choosingColumn"], false);
    assert_eq!(v["highlight"], 0);
    v
}

#[test]
fn row_then_column_never_commits_on_the_first_digit() {
    let (_dir, mut s) = setup();
    for row in 0..5 {
        for col in 0..5 {
            let v = grid(&mut s);
            let select = s.key(0, &(row + 1).to_string(), 0);
            assert_eq!(select["commit"], "");
            assert_eq!(select["raw"], "shi");
            assert_eq!(select["choosingColumn"], true);
            assert_eq!(select["highlight"], row * 5);
            assert_eq!(select["items"], v["items"]);
            let out = s.key(0, &(col + 1).to_string(), 0);
            assert_eq!(out["commit"], v["items"][row * 5 + col]);
            assert_eq!(out["raw"], "");
            assert_eq!(out["expanded"], false);
        }
    }
    let v = grid(&mut s);
    s.key(23, "5", 0);
    assert_eq!(s.key(49, " ", 0)["commit"], v["items"][20]);
}

#[test]
fn grid_paging_missing_cells_click_and_escape() {
    let (_dir, mut s) = setup();
    let v = grid(&mut s);
    s.key(23, "5", 0);
    let next = s.key(24, "=", 0);
    assert_eq!(next["items"].as_array().unwrap().len(), 7);
    assert_eq!(next["page"], 1);
    assert_eq!(next["prev"], true);
    assert_eq!(next["next"], false);
    assert_eq!(next["choosingColumn"], false);
    assert_eq!(s.key(0, "5", 0)["choosingColumn"], false);
    assert_eq!(s.key(0, "2", 0)["highlight"], 5);
    for key in ["3", "5", "7", "0"] {
        let invalid = s.key(0, key, 0);
        assert_eq!(invalid["commit"], "");
        assert_eq!(invalid["raw"], "shi");
        assert_eq!(invalid["highlight"], 5);
    }
    assert_eq!(s.key(27, "-", 0)["items"], v["items"]);
    assert_eq!(s.select(22)["commit"], v["items"][22]);
    let v = grid(&mut s);
    s.key(23, "5", 0);
    assert_eq!(s.key(124, "", 0)["highlight"], 21);
    assert_eq!(s.key(126, "", 0)["highlight"], 16);
    let small = s.key(53, "", 0);
    assert_eq!(small["expanded"], false);
    assert_eq!(small["raw"], "shi");
    assert_eq!(small["items"][0], v["items"][15]);
    assert_eq!(s.key(0, "3", 0)["commit"], v["items"][17]);
    grid(&mut s);
    s.key(0, "5", 0);
    assert_eq!(s.key(51, "", 0)["expanded"], false);
    assert_eq!(s.key(53, "", 0)["raw"], "");
    grid(&mut s);
    assert_eq!(s.key(126, "", 0)["expanded"], false);
    assert_eq!(s.key(53, "", 0)["raw"], "");
}

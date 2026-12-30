//! Exercise the actual quick review path against a private loopback test server.
use serde_json::{json, Value};
use std::{
    fs,
    io::{BufRead, BufReader, ErrorKind, Read, Write},
    net::{TcpListener, TcpStream},
    path::{Path, PathBuf},
    sync::atomic::Ordering,
    thread::sleep,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use xiaoqiu::engine::{Runtime, Session};

const BEFORE: &str = "我明天要去长沙。我想买点牛奶和面包。";
const AFTER: &str = "我明天要去超市。我想买点牛奶和面包。";
const QUICK: i32 = 1;
const POLL: i32 = 3;
const APPLY: i32 = 4;
const READ: i32 = 7;

struct Profile(PathBuf);
impl Drop for Profile {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

// The test thread services requests while polling. The real review worker is
// asynchronous, so no extra server thread or shutdown signal is necessary.
fn respond(mut stream: TcpStream, loaded: bool, choice: &str, confidence: f64) -> &'static str {
    stream.set_nonblocking(false).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    let mut reader = BufReader::new(&stream);
    let mut line = String::new();
    reader.read_line(&mut line).unwrap();
    let mut length = 0;
    for header in reader.by_ref().lines() {
        let header = header.unwrap();
        if header.is_empty() {
            break;
        }
        if let Some((k, v)) = header.split_once(':') {
            if k.eq_ignore_ascii_case("content-length") {
                length = v.trim().parse::<usize>().unwrap();
            }
        }
    }
    let (method, body) = if line.starts_with("GET /health HTTP/") {
        assert_eq!(length, 0);
        (
            "GET",
            json!({
                "status":"ready", "model":"text-decide-clef-2-4bit", "engine":"oMLX",
                "busy":false, "worker_pid":loaded.then_some(12345), "loaded":loaded,
                "idle_seconds":300, "release_in":loaded.then_some(295)
            }),
        )
    } else {
        assert!(line.starts_with("POST /v1/decisions HTTP/"), "{line}");
        assert!((1..=64 * 1024).contains(&length));
        let mut bytes = vec![0; length];
        reader.read_exact(&mut bytes).unwrap();
        let data: Value = serde_json::from_slice(&bytes).unwrap();
        assert!(data["state"]
            .as_str()
            .unwrap()
            .contains("我想买点牛奶和面包"));
        let prior = &data["questions"]["prior"];
        assert_eq!(prior["type"], "choice");
        assert!(!prior["instructions"].as_str().unwrap().is_empty());
        for (label, sentence) in [("A", "我明天要去长沙"), ("B", "我明天要去超市")] {
            assert_eq!(
                prior["criteria"][label]
                    .as_str()
                    .unwrap()
                    .trim_end_matches('。'),
                sentence
            );
        }
        let a = if choice == "A" {
            confidence
        } else {
            1.0 - confidence
        };
        (
            "POST",
            json!({"answers":{"prior":{
                "type":"choice", "choice":choice, "confidence":confidence,
                "probabilities":{"A":a, "B":1.0-a}
            }}}),
        )
    };
    let body = body.to_string();
    write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
    method
}

fn quick(
    s: &mut Session,
    server: &TcpListener,
    loaded: bool,
    choice: &str,
    confidence: f64,
) -> (Value, Vec<&'static str>) {
    let start = Instant::now();
    assert_eq!(s.review(QUICK).unwrap()["started"], true);
    let mut requests = Vec::new();
    loop {
        match server.accept() {
            Ok((stream, _)) => requests.push(respond(stream, loaded, choice, confidence)),
            Err(e) if e.kind() == ErrorKind::WouldBlock => (),
            Err(e) => panic!("{e}"),
        }
        if let Some(edit) = s.review(POLL) {
            return (edit, requests);
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "stalled after {requests:?}"
        );
        sleep(Duration::from_millis(3));
    }
}

fn seed(s: &mut Session) {
    s.reset(false);
    for (keys, text) in [
        ("wmtyqcs", "我明天要去长沙"),
        ("wxmdnnhmb", "我想买点牛奶和面包"),
    ] {
        let mut view = Value::Null;
        for ch in keys.chars() {
            view = s.key(0, &ch.to_string(), 0);
        }
        let start = Instant::now();
        loop {
            sleep(Duration::from_millis(5));
            if let Some(updated) = s.poll() {
                view = updated;
            }
            if start.elapsed() >= Duration::from_millis(120) && view["items"][0] == text {
                break;
            }
            assert!(start.elapsed() < Duration::from_secs(3), "{keys} {view}");
        }
        assert_eq!(s.key(47, ".", 0)["commit"], format!("{text}。"));
    }
    assert_eq!(s.review(READ).unwrap()["before"], BEFORE);
}

#[test]
#[ignore = "requires bundled Core ML models and Apple Silicon, no Clef installation needed"]
fn clef_quick_review() {
    let server = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    server.set_nonblocking(true).unwrap();
    let port = server.local_addr().unwrap().port();
    let profile = Profile(std::env::temp_dir().join(format!(
        "xiaoqiu-clef-{}-{}", std::process::id(),
        SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()
    )));
    fs::create_dir(&profile.0).unwrap();
    let configure = |enabled: bool, scope: &str, only_loaded: bool| {
        let config = json!({"enabled":enabled,"port":port,"timeout":5,"confidence":0.95,
                            "onlyLoaded":only_loaded,"scope":scope});
        fs::write(profile.0.join("clef.json"), config.to_string()).unwrap();
    };
    configure(false, "all", true);
    let root = Path::new("dist/小秋拼音输入法.app/Contents/Resources");
    let rt = Runtime::new(root, &profile.0).unwrap();
    let mut s = Session::new(rt.clone());
    for ch in "wjtbxqsx".chars() {
        s.key(0, &ch.to_string(), 0);
    }
    let start = Instant::now();
    while rt.ane.count.load(Ordering::Relaxed) == 0 || rt.gpu.count.load(Ordering::Relaxed) == 0 {
        assert!(start.elapsed() < Duration::from_secs(60), "{}", rt.status());
        sleep(Duration::from_millis(20));
    }
    // Reuse the same unmodified document. Each run must read the new config.
    seed(&mut s);
    for (enabled, scope) in [(false, "all"), (true, "ambiguous")] {
        configure(enabled, scope, true);
        let (edit, requests) = quick(&mut s, &server, true, "A", 0.999);
        assert!(requests.is_empty(), "{scope} {requests:?}");
        assert_eq!(edit["automatic"], true);
        assert_eq!(edit["after"], AFTER);
    }
    configure(true, "all", true);
    let (edit, requests) = quick(&mut s, &server, false, "A", 0.999);
    assert_eq!(requests, ["GET"]);
    assert_eq!(edit["automatic"], true);
    assert_eq!(edit["after"], AFTER);

    let (edit, requests) = quick(&mut s, &server, true, "A", 0.999);
    assert_eq!(requests, ["GET", "POST"]);
    assert_eq!(edit["veto"], true);
    assert!(edit.get("after").is_none());
    assert!(s.review(APPLY).is_none());
    assert_eq!(s.review(READ).unwrap()["before"], BEFORE);
    seed(&mut s);
    for (confidence, automatic) in [(0.94, false), (0.9986, true)] {
        let (edit, requests) = quick(&mut s, &server, true, "B", confidence);
        assert_eq!(requests, ["GET", "POST"]);
        assert_eq!(edit["automatic"], automatic);
        assert_eq!(edit["before"], BEFORE);
        assert_eq!(edit["after"], AFTER);
        assert_eq!(s.review(READ).unwrap()["before"], BEFORE);
    }

    // With cold starts explicitly allowed, a decision can veto the change
    // even when the simulated service has no model resident.
    configure(true, "all", false);
    let (edit, requests) = quick(&mut s, &server, false, "A", 0.999);
    assert!(
        requests == ["POST"] || requests == ["GET", "POST"],
        "{requests:?}"
    );
    assert_eq!(edit["veto"], true);
    assert!(edit.get("after").is_none());
    assert!(s.review(APPLY).is_none());
    assert_eq!(s.review(READ).unwrap()["before"], BEFORE);

    // A stalled POST must not starve the keyboard or hold future proposals.
    let config = json!({"enabled":true,"port":port,"timeout":1,"confidence":0.95,
                        "onlyLoaded":true,"scope":"all"});
    fs::write(profile.0.join("clef.json"), config.to_string()).unwrap();
    for cancel in [false, true] {
        let start = Instant::now();
        assert_eq!(s.review(QUICK).unwrap()["started"], true);
        let accept = || loop {
            if let Ok((socket, _)) = server.accept() {
                break socket;
            }
            assert!(start.elapsed() < Duration::from_secs(2));
            sleep(Duration::from_millis(3));
        };
        assert_eq!(respond(accept(), true, "B", 1.0), "GET");
        let stalled = accept();
        if cancel {
            s.key(0, "n", 0);
            assert!(s.review(POLL).is_none());
            s.key(53, "", 0);
            assert_eq!(s.review(POLL), Some(json!({})));
            assert!(s.review(APPLY).is_none());
        } else {
            loop {
                if let Some(result) = s.review(POLL) {
                    assert_eq!(result["automatic"], true);
                    assert_eq!(result["after"], AFTER);
                    assert!(start.elapsed() > Duration::from_millis(850));
                    break;
                }
                assert!(start.elapsed() < Duration::from_secs(3));
                sleep(Duration::from_millis(5));
            }
        }
        drop(stalled);
    }
}

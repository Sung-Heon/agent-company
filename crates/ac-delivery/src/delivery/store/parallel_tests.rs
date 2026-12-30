use super::{Backlog, Checks, hosts::read_hosts, overlord, tests::store, tick::tick};
use serde_json::{Value, json};
use std::{
    io::{Read, Write},
    net::{SocketAddr, TcpListener, TcpStream},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

struct MockOverlord {
    base: String,
    addr: SocketAddr,
    stop: Arc<AtomicBool>,
    accepts: Arc<AtomicUsize>,
    max_in_flight: Arc<AtomicUsize>,
    requests: Arc<Mutex<Vec<String>>>,
    handle: Option<JoinHandle<()>>,
}

impl MockOverlord {
    fn start(
        handler: impl Fn(&str, &str) -> (u16, Value, Duration) + Send + Sync + 'static,
    ) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let accepts = Arc::new(AtomicUsize::new(0));
        let in_flight = Arc::new(AtomicUsize::new(0));
        let max_in_flight = Arc::new(AtomicUsize::new(0));
        let requests = Arc::new(Mutex::new(Vec::new()));
        let handler = Arc::new(handler);
        let stop_loop = Arc::clone(&stop);
        let accepts_loop = Arc::clone(&accepts);
        let in_flight_loop = Arc::clone(&in_flight);
        let max_loop = Arc::clone(&max_in_flight);
        let requests_loop = Arc::clone(&requests);
        let handle = thread::spawn(move || {
            let mut workers = Vec::new();
            while let Ok((stream, _)) = listener.accept() {
                if stop_loop.load(Ordering::Relaxed) {
                    break;
                }
                accepts_loop.fetch_add(1, Ordering::Relaxed);
                let handler = Arc::clone(&handler);
                let in_flight = Arc::clone(&in_flight_loop);
                let max_in_flight = Arc::clone(&max_loop);
                let requests = Arc::clone(&requests_loop);
                let stop_conn = Arc::clone(&stop_loop);
                workers.push(thread::spawn(move || {
                    serve_connection(
                        stream,
                        handler,
                        in_flight,
                        max_in_flight,
                        requests,
                        stop_conn,
                    );
                }));
            }
            for worker in workers {
                let _ = worker.join();
            }
        });
        Self {
            base: format!("http://{addr}"),
            addr,
            stop,
            accepts,
            max_in_flight,
            requests,
            handle: Some(handle),
        }
    }

    fn accepts(&self) -> usize {
        self.accepts.load(Ordering::Relaxed)
    }

    fn max_in_flight(&self) -> usize {
        self.max_in_flight.load(Ordering::Relaxed)
    }
}

impl Drop for MockOverlord {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        let _ = TcpStream::connect(self.addr);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

fn read_http_request(stream: &mut TcpStream, stop: &AtomicBool) -> Option<(String, String)> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    let header_end = loop {
        if stop.load(Ordering::Relaxed) {
            return None;
        }
        match stream.read(&mut chunk) {
            Ok(0) => return None,
            Ok(n) => {
                buf.extend_from_slice(&chunk[..n]);
                if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                    break pos;
                }
            }
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::Interrupted
                        | std::io::ErrorKind::WouldBlock
                        | std::io::ErrorKind::TimedOut
                ) =>
            {
                continue;
            }
            Err(_) => return None,
        }
    };
    let head = String::from_utf8_lossy(&buf[..header_end]).into_owned();
    let mut content_len = 0usize;
    for line in head.lines().skip(1) {
        if let Some((name, val)) = line.split_once(':')
            && name.trim().eq_ignore_ascii_case("content-length")
        {
            content_len = val.trim().parse().unwrap_or(0);
        }
    }
    let body_start = header_end + 4;
    while buf.len() < body_start + content_len {
        if stop.load(Ordering::Relaxed) {
            return None;
        }
        match stream.read(&mut chunk) {
            Ok(0) => return None,
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::Interrupted
                        | std::io::ErrorKind::WouldBlock
                        | std::io::ErrorKind::TimedOut
                ) =>
            {
                continue;
            }
            Err(_) => return None,
        }
    }
    let request_line = head.lines().next().unwrap_or_default().to_owned();
    let body = String::from_utf8_lossy(&buf[body_start..body_start + content_len]).into_owned();
    Some((request_line, body))
}

type Handler = Arc<dyn Fn(&str, &str) -> (u16, Value, Duration) + Send + Sync>;

fn serve_connection(
    mut stream: TcpStream,
    handler: Handler,
    in_flight: Arc<AtomicUsize>,
    max_in_flight: Arc<AtomicUsize>,
    requests: Arc<Mutex<Vec<String>>>,
    stop: Arc<AtomicBool>,
) {
    let _ = stream.set_read_timeout(Some(Duration::from_millis(50)));
    while !stop.load(Ordering::Relaxed) {
        let Some((line, body)) = read_http_request(&mut stream, &stop) else {
            break;
        };
        let active = in_flight.fetch_add(1, Ordering::SeqCst) + 1;
        max_in_flight.fetch_max(active, Ordering::SeqCst);
        if let Ok(mut log) = requests.lock() {
            log.push(line.clone());
        }
        let (status, answer, delay) = handler(&line, &body);
        if !delay.is_zero() {
            thread::sleep(delay);
        }
        in_flight.fetch_sub(1, Ordering::SeqCst);
        let payload = answer.to_string();
        let response = format!(
            "HTTP/1.1 {status} OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: keep-alive\r\n\r\n{payload}",
            payload.len()
        );
        if stream.write_all(response.as_bytes()).is_err() || stream.flush().is_err() {
            break;
        }
    }
}

fn pane_json(pane: &str, session_id: &str) -> Value {
    json!({
        "pane": pane,
        "agent": "codex",
        "state": "idle",
        "state_approx": false,
        "pending_questions": 0,
        "session_id": session_id,
        "latest_request": null,
        "pid": 1
    })
}

fn seed_sessions(db: &rusqlite::Connection, sessions: &[(&str, &str)]) {
    for (id, provider) in sessions {
        let doc = json!({
            "id": id,
            "engine": "codex",
            "provider_session": provider,
            "label": id,
            "registered_at": "2026-01-01T00:00:00Z"
        })
        .to_string();
        let thread_id = format!("t-{id}");
        let target_key = format!("session:{id}");
        let target = json!({"kind": "session", "id": id}).to_string();
        let comment_id = format!("c-{id}");
        let source = json!({
            "id": comment_id,
            "timestamp": "2026-01-01T00:00:00Z",
            "kind": "message",
            "role": "user",
            "origin": "ac.workspace",
            "content": [],
            "record": {}
        })
        .to_string();
        db.execute(
            "INSERT INTO workspace_sessions(id,document) VALUES (?1,?2)",
            rusqlite::params![id, doc],
        )
        .unwrap();
        db.execute(
            "INSERT INTO workspace_threads(id,target_key,target,revision,generation,session) VALUES (?1,?2,?3,1,1,?4)",
            rusqlite::params![thread_id, target_key, target, id],
        )
        .unwrap();
        db.execute(
            "INSERT INTO workspace_comments(id,thread,actor,body,recorded_at,source,digest) VALUES (?1,?2,'commander','Hello','2026-01-01T00:00:00Z',?3,'d')",
            rusqlite::params![comment_id, thread_id, source],
        )
        .unwrap();
    }
}

#[test]
fn read_hosts_polls_multiple_hosts_in_parallel_and_preserves_order() {
    let delay = Duration::from_millis(300);
    let peer_a = MockOverlord::start(move |line, _| {
        assert!(line.starts_with("GET /api/sessions?watcher=1 "), "{line}");
        (
            200,
            json!({"host": "peer-a", "sessions": [pane_json("%2", "ps-a")]}),
            delay,
        )
    });
    let peer_b = MockOverlord::start(move |line, _| {
        assert!(line.starts_with("GET /api/sessions?watcher=1 "), "{line}");
        (
            200,
            json!({"host": "peer-b", "sessions": [pane_json("%3", "ps-b")]}),
            delay,
        )
    });
    let peer_c = MockOverlord::start(move |line, _| {
        assert!(line.starts_with("GET /api/sessions?watcher=1 "), "{line}");
        (500, json!({"error": "boom"}), delay)
    });
    let peers_payload = json!({
        "self": "local",
        "peers": [
            {"name": "peer-c", "url": peer_c.base},
            {"name": "peer-a", "url": peer_a.base},
            {"name": "peer-b", "url": peer_b.base}
        ]
    });
    let local = MockOverlord::start(move |line, _| {
        if line.starts_with("GET /api/peers ") {
            (200, peers_payload.clone(), Duration::ZERO)
        } else {
            assert!(line.starts_with("GET /api/sessions?watcher=1 "), "{line}");
            (
                200,
                json!({"host": "local", "sessions": [pane_json("%1", "ps-local")]}),
                delay,
            )
        }
    });

    let started = Instant::now();
    let hosts = read_hosts(Some(&local.base));
    let elapsed = started.elapsed();
    eprintln!("read_hosts(4 hosts x 300ms): {elapsed:?}");

    let names: Vec<&str> = hosts.iter().map(|h| h.name.as_str()).collect();
    assert_eq!(names, vec!["local", "peer-a", "peer-b", "peer-c"]);
    assert_eq!(hosts[0].panes.as_ref().unwrap()[0].pane, "%1");
    assert_eq!(hosts[1].panes.as_ref().unwrap()[0].pane, "%2");
    assert_eq!(hosts[2].panes.as_ref().unwrap()[0].pane, "%3");
    assert!(hosts[3].panes.is_none());
    assert_eq!(
        hosts[3].problem,
        "overlord answered 500 Internal Server Error"
    );
    assert!(
        elapsed < Duration::from_millis(850),
        "expected parallel read_hosts well below 1200ms sequential sum, got {elapsed:?}"
    );
}

#[test]
fn tick_delivers_distinct_panes_in_parallel_and_records_identical_rows() {
    let delay = Duration::from_millis(300);
    let panes = vec![
        pane_json("%1", "ps-1"),
        pane_json("%2", "ps-2"),
        pane_json("%3", "ps-3"),
        pane_json("%4", "ps-4"),
    ];
    let server = MockOverlord::start(move |line, _| {
        if line.starts_with("GET /api/peers ") {
            (200, json!({"self": "local", "peers": []}), Duration::ZERO)
        } else if line.starts_with("GET /api/sessions?watcher=1 ") {
            (
                200,
                json!({"host": "local", "sessions": panes.clone()}),
                Duration::ZERO,
            )
        } else if line.starts_with("POST /api/keys ") {
            (200, json!({"ok": true}), delay)
        } else {
            panic!("unexpected route: {line}");
        }
    });

    let (dir, db) = store();
    seed_sessions(
        &db,
        &[
            ("w1", "ps-1"),
            ("w2", "ps-2"),
            ("w3", "ps-3"),
            ("w4", "ps-4"),
        ],
    );
    drop(db);

    let backlog = Backlog::new(Checks::NONE, Duration::from_secs(60));
    let started = Instant::now();
    tick(
        dir.path(),
        Some(&server.base),
        "http://127.0.0.1:1",
        false,
        &backlog,
    )
    .unwrap();
    let elapsed = started.elapsed();
    eprintln!("tick(4 sessions x 300ms): {elapsed:?}");

    let db = crate::storage::read_database(&dir.path().join("journal.sqlite3")).unwrap();
    let deliveries: Vec<String> = db
        .prepare("SELECT session FROM workspace_deliveries ORDER BY session")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    let acks: Vec<(String, String)> = db
        .prepare("SELECT session, comment FROM workspace_acknowledgements ORDER BY session")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    let receivers: Vec<String> = db
        .prepare("SELECT session FROM workspace_receivers ORDER BY session")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(deliveries, vec!["w1", "w2", "w3", "w4"]);
    assert_eq!(
        acks,
        vec![
            ("w1".into(), "c-w1".into()),
            ("w2".into(), "c-w2".into()),
            ("w3".into(), "c-w3".into()),
            ("w4".into(), "c-w4".into()),
        ]
    );
    assert_eq!(receivers, vec!["w1", "w2", "w3", "w4"]);
    assert!(
        elapsed < Duration::from_millis(850),
        "expected parallel tick delivery well below 1200ms sequential sum, got {elapsed:?}"
    );
}

#[test]
fn tick_serializes_deliveries_targeting_the_same_host_and_pane() {
    let delay = Duration::from_millis(120);
    let pane_active = Arc::new(AtomicUsize::new(0));
    let pane_max = Arc::new(AtomicUsize::new(0));
    let order = Arc::new(Mutex::new(Vec::<String>::new()));
    let pane_active_h = Arc::clone(&pane_active);
    let pane_max_h = Arc::clone(&pane_max);
    let order_h = Arc::clone(&order);
    let server = MockOverlord::start(move |line, body| {
        if line.starts_with("GET /api/peers ") {
            (200, json!({"self": "local", "peers": []}), Duration::ZERO)
        } else if line.starts_with("GET /api/sessions?watcher=1 ") {
            (
                200,
                json!({"host": "local", "sessions": [pane_json("%9", "shared-ps")]}),
                Duration::ZERO,
            )
        } else if line.starts_with("POST /api/keys ") {
            let active = pane_active_h.fetch_add(1, Ordering::SeqCst) + 1;
            pane_max_h.fetch_max(active, Ordering::SeqCst);
            let parsed: Value = serde_json::from_str(body).unwrap();
            if let Ok(mut log) = order_h.lock() {
                log.push(parsed["pane"].as_str().unwrap_or_default().to_owned());
            }
            thread::sleep(delay);
            pane_active_h.fetch_sub(1, Ordering::SeqCst);
            (200, json!({"ok": true}), Duration::ZERO)
        } else {
            panic!("unexpected route: {line}");
        }
    });

    let (dir, db) = store();
    seed_sessions(&db, &[("s1", "shared-ps"), ("s2", "shared-ps")]);
    drop(db);

    let backlog = Backlog::new(Checks::NONE, Duration::from_secs(60));
    tick(
        dir.path(),
        Some(&server.base),
        "http://127.0.0.1:1",
        false,
        &backlog,
    )
    .unwrap();

    assert_eq!(order.lock().unwrap().len(), 2);
    assert_eq!(
        pane_max.load(Ordering::SeqCst),
        1,
        "concurrent POSTs must never race on the same host and pane"
    );
}

#[test]
fn overlord_client_reuses_keep_alive_tcp_connections() {
    let server = MockOverlord::start(move |line, _| {
        if line.starts_with("GET /api/sessions?watcher=1 ") {
            (
                200,
                json!({"host": "local", "sessions": [pane_json("%1", "ps-1")]}),
                Duration::ZERO,
            )
        } else if line.starts_with("POST /api/keys ") {
            (200, json!({"ok": true}), Duration::ZERO)
        } else {
            panic!("unexpected route: {line}");
        }
    });
    let pane: overlord::Pane = serde_json::from_value(pane_json("%1", "ps-1")).unwrap();
    for i in 0..3 {
        let panes = overlord::sessions(&server.base).unwrap();
        assert_eq!(panes.len(), 1);
        let refused =
            overlord::deliver(&server.base, &pane, "ps-1", &format!("d-{i}"), "hi").unwrap();
        assert!(refused.is_none());
    }
    let accepts = server.accepts();
    let total_requests = server.requests.lock().unwrap().len();
    eprintln!("keep-alive reuse: total_requests={total_requests}, tcp_accepts={accepts}");
    assert_eq!(total_requests, 6);
    assert!(
        accepts < total_requests,
        "expected TCP connection reuse across {total_requests} calls, got {accepts} accepts"
    );
    assert_eq!(server.max_in_flight(), 1);
}

use super::tests::{Fake, pause, run_test};
use super::*;
use std::sync::atomic::Ordering::SeqCst;

fn views(wait: Duration, cold: Duration) -> Views {
    let limits = Views::with_limits(wait, MAX_STALE, MAX_IDLE_ENTRIES, MAX_IDLE_BYTES);
    let mut inner = Arc::into_inner(limits.0).unwrap();
    inner.cold = cold;
    Views(Arc::new(inner))
}

#[test]
fn a_bounded_cold_read_answers_building_then_the_same_build_serves_the_next_read() {
    run_test(async {
        let fake = Fake::new(views(Duration::ZERO, Duration::from_millis(50)), true, 0);
        let refused = fake.ask("cold", None, Wait::Bounded).await.unwrap();
        let (status, body) = refused.unwrap_err();
        assert!(building(&(status, Json(body))));
        let waiting = fake.ask("cold", None, Wait::Held);
        pause().await;
        fake.free();
        assert_eq!(waiting.await.unwrap(), Ok((1, false)));
        let next = fake.ask("cold", None, Wait::Bounded).await.unwrap();
        assert_eq!(next.unwrap().0, 1);
        assert_eq!(fake.builds.load(SeqCst), 1);
        fake.state.store(2, SeqCst);
        let held = fake.ask("cold", None, Wait::Bounded).await.unwrap();
        assert_eq!(held, Ok((1, true)));
        fake.free();
        let fake = Fake::new(views(Duration::ZERO, Duration::from_secs(60)), true, 0);
        fake.state.store(-3, SeqCst);
        fake.free();
        let failed = fake.ask("failing", None, Wait::Bounded).await.unwrap();
        let (status, body) = failed.unwrap_err();
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        assert!(!building(&(status, Json(body))));
    });
}

#[test]
fn a_bounded_read_with_a_tag_waits_for_the_build_that_covers_it() {
    run_test(async {
        let fake = Fake::new(views(Duration::ZERO, Duration::from_millis(20)), true, 0);
        fake.free();
        fake.ask("board s", None, Wait::Held)
            .await
            .unwrap()
            .unwrap();
        fake.state.store(2, SeqCst);
        let tagged = fake.ask("board s", Some("\"1\""), Wait::Bounded);
        pause().await;
        assert!(!tagged.is_finished(), "an older scoped board was shown");
        fake.free();
        assert_eq!(tagged.await.unwrap(), Ok((2, false)));
    });
}

#[test]
fn a_bounded_page_load_does_not_get_a_scoped_board_from_before_the_page_opened() {
    run_test(async {
        let fake = Fake::new(views(Duration::ZERO, Duration::from_millis(20)), true, 0);
        fake.free();
        fake.ask("board s", None, Wait::Held)
            .await
            .unwrap()
            .unwrap();
        fake.views.opened();
        fake.state.store(2, SeqCst);
        let refused = fake.ask("board s", None, Wait::Bounded).await.unwrap();
        let (status, body) = refused.unwrap_err();
        assert!(building(&(status, Json(body))));
        fake.free();
        let read = fake.ask("board s", None, Wait::Held).await.unwrap();
        assert_eq!(read.unwrap().0, 2);
    });
}

#[test]
fn revision_runs_off_tokio_workers_and_never_holds_slots_lock() {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let views = Arc::new(views(Duration::ZERO, Duration::from_secs(60)));
        let slots_free = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let entered = Arc::new(std::sync::Barrier::new(2));
        let release = Arc::new(std::sync::Barrier::new(2));
        let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));

        let v_rev = views.clone();
        let free_rev = slots_free.clone();
        let entered_rev = entered.clone();
        let release_rev = release.clone();
        let calls_rev = calls.clone();
        let source = Arc::new(Source {
            revision: Box::new(move || {
                if v_rev.0.slots.try_lock().is_err() {
                    free_rev.store(false, SeqCst);
                }
                if calls_rev.fetch_add(1, SeqCst) == 0 {
                    entered_rev.wait();
                    release_rev.wait();
                }
                Some(1)
            }),
            build: Box::new(|_, _| {
                Ok(Some(
                    Ready::new("\"1\"".into(), &json!({"state": 1})).unwrap(),
                ))
            }),
        });

        let v_read = views.clone();
        let s_read = source.clone();
        let read_task = tokio::spawn(async move {
            let reader = Reader {
                actor: "worker",
                known: None,
                after: None,
                patience: Wait::Held,
                ahead: true,
            };
            v_read.read("k", reader, s_read).await
        });

        let unblocker = std::thread::spawn(move || {
            entered.wait();
            std::thread::sleep(Duration::from_millis(160));
            release.wait();
        });

        let t0 = Instant::now();
        let wakeup = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(15)).await;
            t0.elapsed()
        })
        .await
        .unwrap();
        assert!(
            wakeup < Duration::from_millis(100),
            "Tokio timer stalled for {wakeup:?} during Views::read revision fetch"
        );

        read_task.await.unwrap().unwrap();
        unblocker.join().unwrap();
        assert!(
            slots_free.load(SeqCst),
            "inner.slots was held during (source.revision)()"
        );
    });
}

fn setup_worker_store() -> (tempfile::TempDir, String) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    crate::workspace::store::initialize(root).unwrap();
    crate::workspace::credentials::key(root, None).unwrap();
    crate::workspace::credentials::key(root, Some("administration")).unwrap();
    let db = crate::storage::database(&root.join("journal.sqlite3")).unwrap();
    crate::workspace::threads::authority::register(
        &db,
        "worker-a",
        "codex",
        "prov-a",
        "worker-a",
        "2026-01-01T00:00:00Z",
    )
    .unwrap();
    let token = crate::workspace::credentials::key(root, Some("worker-a")).unwrap();
    drop(db);
    (dir, token)
}

#[test]
fn state_follow_does_not_stall_tokio_timer_wakeups() {
    let (dir, _token) = setup_worker_store();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let app = Arc::new(crate::workspace::server::compare_tests::app(dir.path()));

    runtime.block_on(async {
        let hold_app = app.clone();
        let locked = Arc::new(std::sync::Barrier::new(2));
        let locked_bg = locked.clone();
        let holder = std::thread::spawn(move || {
            let _guard = hold_app.monitor.lock().unwrap();
            locked_bg.wait();
            std::thread::sleep(Duration::from_millis(160));
        });
        locked.wait();
        let follow = tokio::spawn(crate::workspace::server::state::follow(app.clone()));
        let t0 = Instant::now();
        let wakeup = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(15)).await;
            t0.elapsed()
        })
        .await
        .unwrap();
        follow.abort();
        holder.join().unwrap();
        assert!(
            wakeup < Duration::from_millis(100),
            "Tokio timer stalled for {wakeup:?} while App.monitor was held during state::follow"
        );
    });
}

#[test]
fn authenticate_does_not_stall_tokio_timer_wakeups() {
    let (dir, token) = setup_worker_store();
    let root = dir.path();
    let db_path = root.join("journal.sqlite3");

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let mut app_with_origin = crate::workspace::server::compare_tests::app(root);
    app_with_origin.origin = "http://127.0.0.1".into();
    app_with_origin.monitor = Mutex::new(rusqlite::Connection::open_in_memory().unwrap());
    {
        let conn = crate::storage::database(&db_path).unwrap();
        let mode: String = conn
            .pragma_update_and_check(None, "journal_mode", "DELETE", |r| r.get(0))
            .unwrap();
        assert_eq!(mode.to_ascii_lowercase(), "delete");
    }
    let app = Arc::new(app_with_origin);
    let (addr_tx, addr_rx) = std::sync::mpsc::channel();
    let (done_tx, done_rx) = tokio::sync::oneshot::channel::<()>();
    let app_srv = app.clone();
    let srv = runtime.spawn(async move {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        addr_tx.send(listener.local_addr().unwrap()).unwrap();
        let router = axum::Router::new()
            .route("/ping", axum::routing::get(|| async { StatusCode::OK }))
            .layer(axum::middleware::from_fn_with_state(
                app_srv.clone(),
                crate::workspace::server::authenticate,
            ))
            .with_state(app_srv);
        axum::serve(listener, router)
            .with_graceful_shutdown(async move {
                let _ = done_rx.await;
            })
            .await
            .unwrap();
    });
    let url = format!("http://{}/ping", addr_rx.recv().unwrap());

    let agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .build()
        .new_agent();
    assert_eq!(agent.get(&url).call().unwrap().status(), 401);
    assert_eq!(
        agent
            .get(&url)
            .header("Authorization", "Bearer invalid")
            .call()
            .unwrap()
            .status(),
        401
    );
    let wrong_origin = agent
        .get(&url)
        .header("Authorization", &format!("Bearer {token}"))
        .header("Origin", "https://evil.example")
        .call()
        .unwrap();
    assert_eq!(wrong_origin.status(), 403);
    assert!(
        wrong_origin
            .into_body()
            .read_to_string()
            .unwrap()
            .contains("browser origin")
    );

    let exclusive_ready = Arc::new(std::sync::Barrier::new(2));
    let exclusive_bg = exclusive_ready.clone();
    let lock_db = db_path.clone();
    let locker = std::thread::spawn(move || {
        let conn = crate::storage::database(&lock_db).unwrap();
        conn.execute_batch("BEGIN EXCLUSIVE").unwrap();
        exclusive_bg.wait();
        std::thread::sleep(Duration::from_millis(220));
        conn.execute_batch("COMMIT").unwrap();
    });
    exclusive_ready.wait();

    let url_req = url.clone();
    let auth_hdr = format!("Bearer {token}");
    let client = std::thread::spawn(move || {
        let agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .build()
            .new_agent();
        let started = Instant::now();
        let status = agent
            .get(&url_req)
            .header("Authorization", &auth_hdr)
            .header("Origin", "http://127.0.0.1")
            .call()
            .unwrap()
            .status()
            .as_u16();
        (status, started.elapsed())
    });
    std::thread::sleep(Duration::from_millis(30));
    let t0 = Instant::now();
    let wakeup = runtime.block_on(async {
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(15)).await;
            t0.elapsed()
        })
        .await
        .unwrap()
    });
    locker.join().unwrap();
    let (status, client_elapsed) = client.join().unwrap();
    assert_eq!(status, 200);
    assert!(
        client_elapsed >= Duration::from_millis(150),
        "authenticate did not block on SQLite lock: {client_elapsed:?}"
    );
    assert!(
        wakeup < Duration::from_millis(100),
        "Tokio timer stalled for {wakeup:?} during authenticate SQLite lock"
    );

    let _ = done_tx.send(());
    runtime.block_on(srv).unwrap();
}

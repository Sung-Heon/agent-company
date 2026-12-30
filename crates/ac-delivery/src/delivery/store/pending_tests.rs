use super::*;
use crate::delivery::store::tests::store;
use rusqlite::params;

fn seed_threads(db: &Connection, count: usize) {
    db.execute_batch(
        "INSERT INTO workspace_sessions(id,document) VALUES
            ('main-s','{\"id\":\"main-s\",\"engine\":\"codex\",\"provider_session\":\"p-main\",\"label\":\"main-s\",\"registered_at\":\"then\"}'),
            ('worker-a','{\"id\":\"worker-a\",\"engine\":\"codex\",\"provider_session\":\"p-a\",\"label\":\"worker-a\",\"registered_at\":\"then\"}'),
            ('worker-b','{\"id\":\"worker-b\",\"engine\":\"codex\",\"provider_session\":\"p-b\",\"label\":\"worker-b\",\"registered_at\":\"then\"}');
         INSERT INTO workspace_commissions(id,role,document,generation,session,revoked_at,revocation_reason)
            VALUES ('c-main','main','{}',0,'main-s',NULL,NULL);
         INSERT INTO workspace_requests(key,request,receipt)
            VALUES ('bind-main','{\"command\":{\"operation\":\"bind\",\"commission\":\"c-main\",\"session\":\"main-s\"}}','{}');",
    )
    .unwrap();
    for i in 0..count {
        let tid = format!("t-{i:03}");
        let worker = if i % 2 == 0 { "worker-a" } else { "worker-b" };
        db.execute(
            "INSERT INTO workspace_threads(id,target_key,target,revision,generation,session,route_role)
             VALUES (?1,?2,?3,1,1,?4,NULL)",
            params![
                &tid,
                format!("task:{tid}"),
                format!("{{\"kind\":\"task\",\"id\":\"{tid}\"}}"),
                worker,
            ],
        )
        .unwrap();
        if i % 3 == 0 {
            let c1 = format!("c-{i:03}-1");
            let c2 = format!("c-{i:03}-2");
            db.execute(
                "INSERT INTO workspace_comments(id,thread,actor,body,recorded_at,source,digest)
                 VALUES (?1,?2,'commander','first','2026-01-01T00:00:00.000Z','{}','d1')",
                params![&c1, &tid],
            )
            .unwrap();
            db.execute(
                "INSERT INTO workspace_comments(id,thread,actor,body,recorded_at,source,digest)
                 VALUES (?1,?2,?3,'reply','2026-01-01T00:01:00.000Z','{}','d2')",
                params![&c2, &tid, worker],
            )
            .unwrap();
            if i == 0 {
                db.execute(
                    "INSERT INTO workspace_amendments(id,comment,body,recorded_at,source,digest)
                     VALUES ('amend-0',?1,'edited','2026-01-01T00:02:00.000Z','{}','d1-edit')",
                    params![&c1],
                )
                .unwrap();
                db.execute(
                    "INSERT INTO workspace_holds(thread,seconds,document) VALUES (?1, 30, '{}')",
                    params![&tid],
                )
                .unwrap();
            }
        }
        if i % 5 == 0 {
            let acked = format!("ack-{i:03}");
            db.execute(
                "INSERT INTO workspace_comments(id,thread,actor,body,recorded_at,source,digest)
                 VALUES (?1,?2,'commander','done','2026-01-01T00:00:00.000Z','{}','da')",
                params![&acked, &tid],
            )
            .unwrap();
            db.execute(
                "INSERT INTO workspace_acknowledgements(session,comment,recorded_at,amendment)
                 VALUES (?1,?2,'2026-01-01T00:00:05.000Z',0)",
                params![worker, &acked],
            )
            .unwrap();
        }
    }
}

fn reference_pending<C>(
    db: &Connection,
    session: Option<&str>,
    every: &[crate::threads::types::Thread<C>],
    view: View,
) -> Vec<Pending> {
    let main = crate::threads::lifecycle::main_session(db).unwrap();
    let details = if matches!(view, View::Board { detail: true }) {
        "json_group_array(json_object('id',c.id,'actor',c.actor,'recorded_at',c.recorded_at,'body',c.latest_body,'digest',c.latest_digest,'amended_at',c.latest_at) ORDER BY c.sequence)"
    } else {
        "'[]'"
    };
    let mut unread = db
        .prepare(&format!(
            "SELECT COUNT(*),json_group_array(c.id ORDER BY c.sequence) FILTER (WHERE c.actor='commander'),{details} {UNREAD} HAVING COUNT(*)>0"
        ))
        .unwrap();
    let mut expected = Vec::new();
    for thread in every {
        let mut recipients = Vec::new();
        if let Some(assigned) = thread.session.as_deref() {
            recipients.push(assigned);
        }
        if let Some(main) = main.as_deref()
            && !recipients.contains(&main)
        {
            recipients.push(main);
        }
        for recipient in recipients
            .into_iter()
            .filter(|recipient| session.is_none_or(|s| s == *recipient))
        {
            if let Some(row) = unread
                .query(params![thread.id, recipient])
                .unwrap()
                .next()
                .unwrap()
            {
                expected.push(Pending {
                    count: usize::try_from(row.get::<_, i64>(0).unwrap()).unwrap(),
                    commander: serde_json::from_str(&row.get::<_, String>(1).unwrap()).unwrap(),
                    messages: serde_json::from_str(&row.get::<_, String>(2).unwrap()).unwrap(),
                    due_at: match view {
                        View::Board { .. } => due(db, &thread.id, recipient).unwrap(),
                        View::Count => None,
                    },
                    thread: thread.id.clone(),
                    session: recipient.to_owned(),
                });
            }
        }
    }
    expected
}

fn count_calls<T>(f: impl FnOnce() -> T) -> (T, usize) {
    UNREAD_BATCH_CALLS.with(|calls| calls.set(0));
    let out = f();
    let used = UNREAD_BATCH_CALLS.with(std::cell::Cell::get);
    (out, used)
}

#[test]
fn batched_pending_matches_per_thread_unread_with_constant_query_count() {
    for thread_count in [5, 50] {
        let (_root, db) = store();
        seed_threads(&db, thread_count);
        let routes = threads::read(&db, |_, _| Ok(())).unwrap();
        refresh(&db, None, &routes, &Notices::NONE).unwrap();

        for view in [
            View::Count,
            View::Board { detail: false },
            View::Board { detail: true },
        ] {
            for session in [None, Some("worker-a"), Some("main-s")] {
                let expected = reference_pending(&db, session, &routes, view);
                let (actual, queries) =
                    count_calls(|| pending_refreshed(&db, session, &routes, None, view).unwrap());
                assert_eq!(queries, 1, "thread_count={thread_count}");
                assert_eq!(
                    serde_json::to_value(&actual).unwrap(),
                    serde_json::to_value(&expected).unwrap(),
                    "thread_count={thread_count}"
                );
            }
        }

        let ((waiting, found_targets), queries) =
            count_calls(|| targets(&db, None, &Notices::NONE).unwrap());
        assert_eq!(queries, 1, "targets thread_count={thread_count}");
        assert!(!waiting.is_empty());
        assert!(!found_targets.is_empty());
    }
}

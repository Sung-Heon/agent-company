use super::receipt_fact_selected_ids;
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

struct Fixture {
    db: Connection,
    cases: i64,
    acks: i64,
}

impl Fixture {
    fn new() -> Self {
        let mut db = Connection::open_in_memory().unwrap();
        let transaction = crate::journal::store::begin(&mut db).unwrap();
        transaction.commit().unwrap();
        db.execute_batch(
            r#"
            PRAGMA foreign_keys = ON;
            INSERT INTO missions(id,document) VALUES ('m-fact','{}');
            INSERT INTO workspace_sessions(id,document) VALUES
                ('old1','{"engine":"fixture","provider_session":"p-old1"}'),
                ('old2','{"engine":"fixture","provider_session":"p-old2"}'),
                ('cur','{"engine":"fixture","provider_session":"p-cur"}'),
                ('worker','{"engine":"fixture","provider_session":"p-worker"}');
            INSERT INTO workspace_commissions(id,role,document,generation,session,revoked_at,revocation_reason) VALUES
                ('m-old1','main','{}',1,'old1','then','rotated'),
                ('m-old2','main','{}',1,'old2','then','rotated'),
                ('m-worker','main','{}',1,'worker','then','rotated'),
                ('m-cur','main','{}',1,'cur',NULL,NULL);
            "#,
        )
        .unwrap();
        let request = |operation: &str, session: Option<&str>| {
            let mut command = json!({"operation": operation});
            if let Some(session) = session {
                command["session"] = json!(session);
            }
            json!({"actor":"commander","command":command}).to_string()
        };
        for (sequence, key, operation, session) in [
            (1_i64, "bind-old1", "bind", Some("old1")),
            (1_000_000, "revoke-old1", "revoke_commission", None),
            (2_000_000, "bind-old2", "bind", Some("old2")),
            (3_000_000, "revoke-old2", "revoke_commission", None),
            (4_000_000, "bind-worker", "bind", Some("worker")),
            (5_000_000, "revoke-worker", "revoke_commission", None),
            (6_000_000, "bind-cur", "bind", Some("cur")),
        ] {
            db.execute(
                "INSERT INTO workspace_requests(sequence,key,request,receipt) VALUES (?1,?2,?3,'{}')",
                params![sequence, key, request(operation, session)],
            )
            .unwrap();
        }
        Self {
            db,
            cases: 0,
            acks: 0,
        }
    }

    fn run(&self, sql: &str, params: impl rusqlite::Params) {
        self.db.execute(sql, params).unwrap();
    }

    fn request(&self, sequence: i64, key: &str, actor: &str, command: Value) {
        let request = json!({"actor": actor, "command": command}).to_string();
        self.run(
            "INSERT INTO workspace_requests(sequence,key,request,receipt) VALUES (?1,?2,?3,'{}')",
            params![sequence, key, request],
        );
    }

    fn case(&mut self, follows_main: bool, rows: &[&str]) -> Vec<String> {
        self.cases += 1;
        let index = self.cases;
        let (thread, comment, question) = (
            format!("t-{index}"),
            format!("c-{index}"),
            format!("q-{index}"),
        );
        let generation = if follows_main { 6 } else { 1 };
        self.run(
            "INSERT INTO tasks(id,mission,document) VALUES (?1,'m-fact','{}')",
            [&thread],
        );
        self.run(
            "UPDATE workspace_threads SET session='worker',route_role=?2,generation=?3 WHERE id=?1",
            params![thread, follows_main.then_some("main"), generation],
        );
        let source = if follows_main {
            "{}"
        } else {
            r#"{"kind":"answer"}"#
        };
        self.run(
            "INSERT INTO workspace_comments(sequence,id,thread,actor,body,recorded_at,source,digest) VALUES (?1,?2,?3,'commander','receipt fact','then',?4,'d')",
            params![index, comment, thread, source],
        );
        self.run(
            r#"INSERT INTO workspace_questions(sequence,id,thread,document) VALUES (?1,?2,?3,'{"actor":"cur"}')"#,
            params![index, question, thread],
        );
        self.request(
            7_000_000 + index,
            &question,
            "cur",
            json!({"operation":"question","thread":thread}),
        );
        self.run(
            "INSERT INTO workspace_answers(id,question) VALUES (?1,?2)",
            [&comment, &question],
        );
        for (position, kind) in rows.iter().enumerate() {
            let name = format!("{kind}-{index}-{position}");
            let session = match *kind {
                "sent" => "old2",
                "receiver_ack" => "worker",
                _ => "old1",
            };
            self.run(
                "INSERT OR IGNORE INTO workspace_acknowledgements(session,comment,recorded_at,amendment) VALUES (?1,?2,'then',0)",
                [session, &comment],
            );
            match *kind {
                "acknowledged" | "ignored_digest" | "ignored_tenure" | "receiver_ack" => {
                    let tenure = match *kind {
                        "ignored_tenure" => 1_500_000,
                        "receiver_ack" => 4_500_000,
                        _ => 10,
                    };
                    let digest = if *kind == "ignored_digest" {
                        "other"
                    } else {
                        "d"
                    };
                    self.acks += 1;
                    self.request(
                        tenure + self.acks,
                        &name,
                        session,
                        json!({"operation":"acknowledge","thread":thread,"comment":comment,"digest":digest}),
                    );
                }
                "hook" | "seen" | "sent" | "ignored_identity" => {
                    let generation = if *kind == "sent" && follows_main {
                        2
                    } else {
                        generation
                    };
                    let seen = matches!(*kind, "seen" | "ignored_identity");
                    let mut document = json!({
                        "id": if *kind == "ignored_identity" { "wrong" } else { &name },
                        "thread": thread,
                        "session": session,
                        "generation": generation,
                        "provider_session": format!("p-{session}"),
                        "messages": [{"id": comment, "digest": "d"}],
                    });
                    if *kind == "hook" {
                        document["hook"] = json!(true);
                    }
                    if *kind != "sent" {
                        document["log"] = json!(1);
                    }
                    self.run(
                        "INSERT INTO workspace_deliveries(id,thread,session,generation,document,sent_at,seen_at) VALUES (?1,?2,?3,?4,?5,'then',?6)",
                        params![name, thread, session, generation, document.to_string(), seen.then_some("then")],
                    );
                }
                other => panic!("unknown stored receipt kind {other}"),
            }
        }
        let selected = receipt_fact_selected_ids(&self.db, &thread, "cur").unwrap();
        assert!(
            selected.is_empty() || selected == [comment.clone()],
            "{selected:?}"
        );
        let evidence: Option<String> = self
            .db
            .query_row(
                "SELECT evidence FROM prior_main WHERE comment=?1",
                [&comment],
                |row| row.get(0),
            )
            .optional()
            .unwrap();
        if rows.len() == 1 {
            let kind = rows[0];
            let expected = match kind {
                "ignored_digest" | "ignored_identity" | "ignored_tenure" => None,
                "receiver_ack" => (!follows_main).then_some("acknowledged"),
                other => Some(other),
            };
            assert_eq!(
                evidence.as_deref(),
                expected,
                "stored row {kind} was classified as {evidence:?}"
            );
        }
        selected
    }
}

#[test]
fn stored_receipt_evidence_matches_production_delivery_sql_on_every_sample() {
    let output: Value = crate::test_lean::evaluate_args("delivery", &["receipt-cases"], &());
    let modules = output.as_array().unwrap();
    assert_eq!(modules.len(), 1);
    assert_eq!(modules[0][0], "receipt::receipt_evidence");
    let rows = modules[0][1].as_array().unwrap();
    assert_eq!(rows.len(), 274);
    let mut fixture = Fixture::new();
    for row in rows {
        let follows_main = row[0].as_bool().unwrap();
        let kinds: Vec<&str> = row[1]
            .as_array()
            .unwrap()
            .iter()
            .map(|kind| kind.as_str().unwrap())
            .collect();
        let expected = row[2].as_bool().unwrap();
        let selected = fixture.case(follows_main, &kinds);
        assert_eq!(
            selected.is_empty(),
            expected,
            "receipt_evidence for follows_main={follows_main}, rows={kinds:?}, selected={selected:?}"
        );
    }
}

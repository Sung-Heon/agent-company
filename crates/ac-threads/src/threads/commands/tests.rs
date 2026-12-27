use super::*;
use crate::{journal, storage, threads};

mod amended;
mod guarded;
mod owing;
mod promised;
mod retracted;
mod silent;

struct Store {
    root: tempfile::TempDir,
    db: Connection,
}

impl Store {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let mut db = storage::database(&root.path().join("journal.sqlite3")).unwrap();
        journal::store::begin(&mut db).unwrap().commit().unwrap();
        db.execute_batch(threads::main_history::INDEXES).unwrap();
        let store = Self { root, db };
        for id in ["worker-a", "worker-b"] {
            store.apply(id, "commander", json!({"operation":"register","session":id,"engine":"codex","provider_session":format!("fixture-{id}"),"label":id}));
        }
        store
    }

    fn command(&self, key: &str, actor: &str, command: Value) -> Result<Value> {
        let request: Request =
            serde_json::from_value(json!({"key":key,"actor":actor,"command":command}))?;
        let encoded = serde_json::to_string(&request)?;
        let tx = self.db.unchecked_transaction()?;
        if let Some(receipt) = replay(&tx, key, &encoded)? {
            return Ok(receipt);
        }
        let opening = open(&tx, &request, &encoded)?;
        let admitted = ask(&tx, &opening)?.admit(&tx)?;
        let result = execute(&tx, self.root.path(), &admitted)?;
        let receipt = admitted.settle(&tx, result)?.record(&tx, "fixture", None)?;
        tx.commit()?;
        Ok(receipt)
    }

    fn apply(&self, key: &str, actor: &str, command: Value) -> Value {
        let receipt = self.command(key, actor, command);
        receipt.unwrap_or_else(|error| panic!("{key}: {error}"))
    }

    fn reject(&self, key: &str, actor: &str, command: Value) -> String {
        let before = self.rows();
        let error = self.command(key, actor, command).expect_err(key);
        assert_eq!(self.rows(), before, "{key}");
        error.to_string()
    }

    fn rows(&self) -> Vec<String> {
        let tables =
            "SELECT name FROM sqlite_schema WHERE type='table' AND sql LIKE 'CREATE TABLE%'";
        let mut tables = self.db.prepare(tables).unwrap();
        let tables = tables.query_map([], |row| row.get::<_, String>(0)).unwrap();
        let mut found = Vec::new();
        for table in tables {
            let mut rows = self
                .db
                .prepare(&format!("SELECT * FROM {}", table.unwrap()))
                .unwrap();
            let columns = rows.column_count();
            let mut rows = rows.query([]).unwrap();
            while let Some(row) = rows.next().unwrap() {
                let cells = (0..columns).map(|i| format!("{:?}", row.get_ref(i).unwrap()));
                found.push(cells.collect());
            }
        }
        found
    }

    fn text(&self, query: &str) -> String {
        self.db.query_row(query, [], |row| row.get(0)).unwrap()
    }

    fn number(&self, query: &str) -> i64 {
        self.db.query_row(query, [], |row| row.get(0)).unwrap()
    }

    fn start(&self, capabilities: &[&str]) -> String {
        let made = self.apply("intent", "commander", json!({"operation":"discuss","target":{"kind":"main"},"body":"Own this journey.","session":null}));
        self.apply("commission", "commander", json!({"operation":"commission","role":"main","sessions":["worker-a","worker-b"],"scope":{"kind":"company"},"capabilities":capabilities,"source":self.source(),"reason":"Fixture"}));
        self.apply("bind-a", "worker-a", json!({"operation":"bind","commission":"commission","generation":0,"session":"worker-a","reason":"Fixture","evidence":[{"reference":"fixture","observation":"Registered."}]}));
        made["result"]["thread"].as_str().unwrap().to_owned()
    }

    fn source(&self) -> Value {
        let digest = self.text("SELECT digest FROM workspace_comments WHERE id='intent'");
        json!({"session":"ac.workspace","event":"intent","snapshot":digest})
    }

    fn goal(&self, thread: &str) -> Value {
        let interpret = json!({"operation":"interpret","thread":thread,"basis":self.basis(thread),"mission":null,"mission_revision":null,"title":"First use works","intent":"Make the actual conversation journey usable without per-case operator dispatch.","source":self.source(),"reason":"Interpret the preserved standing intent"});
        self.apply("goal", "worker-a", interpret)["result"]["object"].clone()
    }

    fn work(&self, thread: &str, mission: &Value) -> Value {
        json!({"operation":"work","thread":thread,"basis":self.basis(thread),"mission":mission,"mission_revision":1,"title":"Repair the observed journey","requirements":"Retain the failure control and verify the consumer path.","consumer":"worker-b","session":null})
    }

    fn basis(&self, thread: &str) -> Value {
        let mut threads = threads::all(&self.db).unwrap().into_iter();
        let found = threads.find(|t| t.id == thread).unwrap();
        serde_json::to_value(found).unwrap()["basis"].clone()
    }
}

const EVERY: [&str; 5] = ["create", "work", "manage", "assess", "publish"];

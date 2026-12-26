use super::*;

mod accounts;

#[test]
fn stored_roles_restart_with_their_cursors() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let old = storage::database(&dir.path().join("usage.sqlite3"))?;
    old.execute_batch(
        "CREATE TABLE sources(source TEXT PRIMARY KEY, cli TEXT, role TEXT, cursor TEXT);
         CREATE TABLE events(source TEXT, event TEXT, at INTEGER, provider TEXT, model TEXT, input INTEGER,
           read INTEGER, write INTEGER, output INTEGER, noncached INTEGER, PRIMARY KEY(source,event));
         INSERT INTO sources VALUES('s','claude','main','{\"offset\":99}');
         INSERT INTO events VALUES('s','e',1,'p','m',1,0,0,1,1);",
    )?;
    drop(old);
    let db = database(dir.path())?;
    let left: (i64, i64) = db.query_row(
        "SELECT (SELECT count(*) FROM sources),(SELECT count(*) FROM events)",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    assert_eq!(left, (0, 0));
    db.execute("INSERT INTO sources VALUES('s','claude',NULL)", [])?;
    drop(db);
    let count: i64 =
        database(dir.path())?.query_row("SELECT count(*) FROM sources", [], |r| r.get(0))?;
    assert_eq!(count, 1, "a current store is kept");
    Ok(())
}

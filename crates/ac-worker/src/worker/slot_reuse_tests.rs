use super::{
    cron_recovery::{lock, owner, recover, spawned, starting},
    holdings, members, slots,
    wake_files::{group_file, marker, progress_file},
};
use crate::test_child::{in_a_child, repository};
use serde_json::json;
use std::{os::unix::process::CommandExt, path::Path};

#[test]
fn a_reused_slot_shows_only_its_present_claim() {
    in_a_child(|root| {
        repository(root);
        let _guard = lock().unwrap();
        let cli = ac_agents::worker::TURNS[0].name;
        let cron = owner(cli).unwrap();
        let claim = |owner: &str| {
            let claim = slots::claim(&root.join("repo"), owner, "HEAD").unwrap();
            let field = |name: &str| claim[name].as_str().unwrap().to_owned();
            (std::path::PathBuf::from(field("tree")), field("token"))
        };
        let held = || holdings::held(&[]).unwrap();
        let tasks = || held().into_iter().map(|slot| slot.task).collect::<Vec<_>>();
        let covers =
            |task: &str, sortie: &str| holdings::hold(&held(), task, Some(sortie)).is_some();
        let mut turn = std::process::Command::new("sleep")
            .arg("60")
            .current_dir("/")
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .process_group(0)
            .spawn()
            .unwrap();
        let group = turn.id();
        let begin = |tree: &Path, token: &str, task: &str, sortie: &str| {
            starting(
                tree,
                token,
                &cron,
                Some((task, sortie, "cron")),
                &[],
                Path::new("/dev/null"),
            )
            .unwrap();
            spawned(tree, group).unwrap();
        };
        let member = || members::members("http://127.0.0.1:1", 1).unwrap().remove(0);
        let some = |task: &str| Some(task.to_owned());

        let (tree, token) = claim(&cron);
        begin(&tree, &token, "old", "s1");
        assert!(covers("old", "s1"));
        assert!(!covers("old", "s2"));
        assert!(holdings::hold(&held(), "old", None).is_none());
        assert!(holdings::already_held(&held(), "old", Some("s1")));
        assert!(!covers("old", "s2"));
        assert!(covers(
            "extra",
            &format!("ws-{}take", super::wake_files::prefix(&cron))
        ));
        let row = member();
        assert_eq!(row.agent.as_deref(), Some(cli));
        assert_eq!(
            (row.name, row.task, row.sortie),
            (None, some("old"), some("s1")),
            "a wake is known by its turn, not by its slot owner"
        );
        slots::release(&token, true).unwrap();
        let stale = token;
        let (_, token) = claim(&format!("{}1", holdings::prefix("new")));
        assert!(holdings::already_held(&held(), "new", None));
        std::fs::write(tree.join("new-work"), "keep this").unwrap();
        assert!(slots::release_preserving(&stale, "old").is_err());
        assert_eq!(slots::uncommitted(&tree).unwrap(), "?? new-work");
        assert!(
            slots::line(&tree, &["branch", "--list", "saved/*"])
                .unwrap()
                .is_empty()
        );
        std::fs::create_dir_all(tree.join(".worker")).unwrap();
        std::fs::write(
            tree.join(".worker/worker.json"),
            json!({"task":"new"}).to_string(),
        )
        .unwrap();
        assert_eq!(tasks(), [some("new")], "only the window's task is held");
        std::fs::write(
            tree.join(".worker/worker.json"),
            json!({"task":"new","pid":i32::MAX}).to_string(),
        )
        .unwrap();
        assert!(!holdings::already_held(&held(), "new", None));
        assert_eq!(held()[0].task, some("new"));
        slots::release(&token, true).unwrap();
        let (_, token) = claim(&cron);
        assert_eq!(
            (tasks(), member().agent),
            (vec![None], None),
            "the next turn has not begun"
        );
        assert_eq!(
            recover().unwrap().released,
            [token],
            "it ended before it began"
        );

        let (tree, token) = claim(&cron);
        begin(&tree, &token, "old", "s1");
        slots::release(&token, true).unwrap();
        let (tree, token) = claim(&cron);
        begin(&tree, &token, "next", "s2");
        assert!(covers("next", "s2"));
        let current = std::fs::read(marker(&tree).unwrap()).unwrap();
        std::fs::write(
            marker(&tree).unwrap(),
            json!({"token":"0.0","owner":cron,"handed":"old","sortie":"s1"}).to_string(),
        )
        .unwrap();
        assert!(!covers("old", "s1"), "the old claim is gone");
        assert_eq!((member().task, member().sortie), (None, None));
        std::fs::write(marker(&tree).unwrap(), current).unwrap();
        turn.kill().unwrap();
        turn.wait().unwrap();
        assert!(!covers("next", "s2"), "an ended turn holds no task");
        let recorded = group_file(&tree).unwrap();
        std::fs::write(&recorded, "unreadable").unwrap();
        assert!(covers("next", "s2"), "unknown process state stays held");
        std::fs::write(&recorded, group.to_string()).unwrap();
        assert_eq!(recover().unwrap().released, [token]);
        for file in [progress_file, marker, group_file] {
            assert!(!file(&tree).unwrap().exists(), "{:?}", file(&tree));
        }
    });
}

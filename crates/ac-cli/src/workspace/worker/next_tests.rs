use super::*;
use crate::workspace::board::{GoalCondition, GoalWork, generated::Square};
use crate::workspace::types::Thread;
use crate::workspace::worker::selection::{member_rows, tests as fixture};

const AT: &str = "2026-12-20T00:00:00Z";

fn reviewers(journal: &Journal) -> std::collections::HashMap<String, String> {
    journal
        .tasks
        .iter()
        .filter(|task| task.requirements().consumer == "commander")
        .map(|task| (task.id.clone(), "commander".to_owned()))
        .collect()
}

fn run(
    db: &Connection,
    tasks: &[Task],
    goals: &[Goal],
    threads: &[Thread<()>],
    degraded: Slow,
) -> Option<NextWork> {
    let j = fixture::journal(tasks.to_vec());
    let rows = member_rows(&j, goals, threads, &[]);
    let reviewers = reviewers(&j);
    let work = (goals, &rows[..]);
    project::<()>(db, &j, work, (threads, &[]), degraded, &reviewers, None).unwrap()
}

fn chosen(
    db: &Connection,
    tasks: &[Task],
    goals: &[Goal],
    owners: &[(&str, Option<&str>)],
) -> NextWork {
    let threads: Vec<_> = owners
        .iter()
        .map(|(task, owner)| fixture::thread(task, *owner, None))
        .collect();
    run(db, tasks, goals, &threads, None).unwrap()
}

fn task(id: &str, phase: Phase, consumer: &str) -> Task {
    let mut task = fixture::task(id, "1. check", AT);
    task.state.phase = phase;
    task.current_sortie = (phase == Phase::Running).then(|| format!("s-{id}"));
    task.revisions[0].consumer = consumer.into();
    task
}

fn work(task: &str, phase: Phase) -> GoalWork {
    let condition = |text: String, square| GoalCondition { text, square };
    GoalWork {
        judge: "commander".into(),
        phase,
        conditions: vec![
            condition(format!("met {task}"), Square::Met),
            condition(format!("condition {task}"), Square::Unmet),
            condition(format!("later {task}"), Square::Unmet),
        ],
        ..fixture::work(task)
    }
}

fn goal(mission: &str, closed: bool, work: Vec<GoalWork>) -> Goal {
    Goal {
        mission: mission.into(),
        closed,
        outcome: closed.then_some(GoalOutcome::Achieved),
        work,
        ..fixture::goal(&[])
    }
}

fn empty_db() -> Connection {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch("CREATE TABLE workspace_requests(key TEXT, request TEXT);")
        .unwrap();
    db
}

#[test]
fn hold_or_queue_is_skipped_for_a_later_actionable_condition() {
    let tasks = ["t1", "t2", "t3"].map(|id| task(id, Phase::Reported, "commander"));
    let mut held = work("t1", Phase::Reported);
    held.held = true;
    let mut queued = work("t2", Phase::Reported);
    queued.queued = true;
    let goals = [goal(
        "m1",
        false,
        vec![held, queued, work("t3", Phase::Reported)],
    )];
    let owners = [("t1", None), ("t2", None), ("t3", None)];
    let next = chosen(&empty_db(), &tasks, &goals, &owners);
    assert_eq!(next.action, "assess");
    assert_eq!(next.task.as_deref(), Some("t3"));
    assert_eq!(next.condition.as_deref(), Some("condition t3"));
    assert_eq!(next.phase, Some(Phase::Reported));
}

#[test]
fn all_blocked_returns_the_first_reason_by_goal_and_task_and_an_open_goal_wins() {
    let tasks = ["t1", "t2", "t3"].map(|id| task(id, Phase::Reported, "commander"));
    let mut held = work("t1", Phase::Reported);
    held.held = true;
    held.standing = "Held".into();
    let mut queued = work("t2", Phase::Reported);
    queued.queued = true;
    let mut undecided = work("t3", Phase::Reported);
    undecided.undecided = true;
    let owners = [("t1", None), ("t2", None), ("t3", None)];
    let mut goals = vec![
        goal("m2", false, vec![undecided]),
        goal("m1", false, vec![queued, held]),
    ];
    let next = chosen(&empty_db(), &tasks, &goals, &owners);
    assert_eq!(next.action, "stop");
    assert_eq!(next.reason, "hold:t1:Held");

    goals[1].work = vec![work("t1", Phase::Reported)];
    goals[1].mission = "m3".into();
    let next = chosen(&empty_db(), &tasks, &goals, &owners);
    assert_eq!(next.action, "assess");
    assert_eq!(next.task.as_deref(), Some("t1"));
}

#[test]
fn waiting_and_running_route_to_their_owner() {
    let tasks = [
        task("w1", Phase::Waiting, "commander"),
        task("r1", Phase::Running, "commander"),
    ];
    let mut waiting = work("w1", Phase::Waiting);
    waiting.why = Some("upstream answers".into());
    let owners = [("w1", Some("worker-a")), ("r1", Some("worker-b"))];
    let goals = [goal("m1", false, vec![waiting])];
    let next = chosen(&empty_db(), &tasks, &goals, &owners);
    assert_eq!(next.action, "resume");
    assert_eq!(next.actor.as_deref(), Some("worker-a"));
    assert_eq!(next.why.as_deref(), Some("upstream answers"));

    let goals = [goal("m1", false, vec![work("r1", Phase::Running)])];
    let next = chosen(&empty_db(), &tasks, &goals, &owners);
    assert_eq!(next.action, "work");
    assert_eq!(next.actor.as_deref(), Some("worker-b"));
}

#[test]
fn a_report_without_a_known_reviewer_is_not_offered_for_assessment() {
    let tasks = [task("t1", Phase::Reported, "missing-reviewer")];
    let goals = [goal("m1", false, vec![work("t1", Phase::Reported)])];
    let next = chosen(&empty_db(), &tasks, &goals, &[("t1", None)]);
    assert_eq!(next.action, "stop");
    assert!(
        next.reason.starts_with("assess_unavailable:"),
        "{}",
        next.reason
    );
}

#[test]
fn cost_limit_blocks_running_task_and_its_goal_does_not_hide_later_goal() {
    let tasks = [
        task("r1", Phase::Running, "commander"),
        task("t2", Phase::Reported, "commander"),
    ];
    let db = empty_db();
    db.execute(
        "INSERT INTO workspace_requests VALUES('limit',?1)",
        [serde_json::json!({"command":{"operation":"wait","task":"r1","sortie":"s-r1","worker_limit":{"kind":"go_limit"}}}).to_string()],
    )
    .unwrap();
    let owners = [("r1", Some("worker-a")), ("t2", None)];
    let mut goals = vec![goal("m1", false, vec![work("r1", Phase::Running)])];
    let next = chosen(&db, &tasks, &goals, &owners);
    assert_eq!(next.action, "stop");
    assert_eq!(next.reason, "cost_limit:r1");

    goals.push(goal("m2", false, vec![work("t2", Phase::Reported)]));
    let next = chosen(&db, &tasks, &goals, &owners);
    assert_eq!(next.action, "assess");
    assert_eq!(next.task.as_deref(), Some("t2"));
}

#[test]
fn the_recorded_outcome_not_the_phase_of_the_work_names_the_stop_reason() {
    let db = empty_db();
    let accepted = || vec![work("a1", Phase::Accepted)];
    let reason = |goal: Goal| {
        let next = chosen(&db, &[], &[goal], &[]);
        assert_eq!(next.action, "stop");
        next.reason
    };
    for (outcome, expected) in [
        (GoalOutcome::Achieved, "achieved:"),
        (GoalOutcome::Stopped, "stopped:"),
        (GoalOutcome::Legacy, "closed:"),
    ] {
        let mut closed = goal("m1", true, accepted());
        closed.outcome = Some(outcome);
        let reason = reason(closed);
        assert!(reason.starts_with(expected), "{reason}");
    }
    let mut awaiting = goal("m1", false, accepted());
    awaiting.awaiting_outcome = true;
    assert_eq!(reason(awaiting), "awaiting_outcome:m1");
    let empty = goal("m2", false, vec![]);
    assert_eq!(reason(empty), "open_without_work:m2");
}

#[test]
fn a_fresh_degradation_is_next_once_nothing_is_left_to_take_even_beside_closed_goals() {
    let db = empty_db();
    let degraded = Some(("regression", Some("b")));
    assert!(run(&db, &[], &[], &[], None).is_none());
    let next = run(&db, &[], &[], &[], degraded).unwrap();
    assert_eq!(next.action, "degradation");
    assert_eq!(next.actor.as_deref(), Some("main"));
    assert_eq!(
        (&*next.reason, next.why.as_deref()),
        ("regression", Some("b"))
    );
    let achieved = [goal("m1", true, vec![work("a1", Phase::Accepted)])];
    let fresh = run(&db, &[], &achieved, &[], degraded).unwrap();
    assert_eq!(fresh.action, "degradation", "{fresh:?}");
    let closed = run(&db, &[], &achieved, &[], None).unwrap();
    assert!(closed.reason.starts_with("achieved:"), "{}", closed.reason);
}

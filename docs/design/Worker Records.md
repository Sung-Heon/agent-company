---
profile: design
---

The board and workers use the workspace journal to decide who owns a task.
A finished worker's files must never hide ready work, and a lost reply must never start two workers on the same take.

## Existing practice

[The worker contract](<../../crates/ac-worker/src/worker/Worker Contract.md#whose-authority>) already gives each successful take a journal sortie.
[The wake](<Cron Wake.md>) can pass that sortie to the CLI and use local observations to tell whether the turn still runs.

## Comparison

| Option | Capability and tradeoffs | Evidence |
|---|---|---|
| Take before launch and pass the receipt | One owner across machines, with a fresh controller read before launch | The journal checks the mission revision, task revision and generation in the claim transaction |
| Reconcile each machine's task list on read | Saves the launch round trip but every reader must detect stale entries | In #1365 two finished slots hid ready work for 86 selections |
| Replicate ownership into a database per machine | Permits offline reads but requires agreement across writers after reconnect | [State ownership](<../adr/State Ownership.md>) gives the controller sole write authority |

## Smaller alternative

Dropping only the local task list leaves the member display with a second binding that can outlive a rejection.

## Inventory

| Record or setting | Writer and readers | What can be derived and what remains |
|---|---|---|
| Selection `expected`, take receipt, current sortie | Controller to wake, member and board | The journal supplies the claim basis, current owner and saved commit |
| `cron-wake.tasks`, `cron-member.json`, `AC_CRON_TASKS`, `AC_CRON_MEMBER` | Omit the apply client's intent log and member binding from recovery and surveys | A committed take is in the journal even when its reply is lost |
| `cron-handed` | Retire the wake's last task name | The current sortie and cursor select the next continuation |
| `cron-offered-*` | Wake to next wake | Count local launch attempts for each unread message version. The journal cannot observe attempts interrupted before a reply |
| `worker-seat.lock`, `network-hold` | Seat loop and network checks to local starters | Serialize reservations and stop launches while network access is restricted |
| `prompt.txt`, `usage.sqlite3` | Window preparation to CLI entry, usage collection to allowance checks | Keep local launch input and measured usage separate from journal ownership |
| `cron-wake.json`, `cron-wake.group`, `AC_CRON_OWNER` | Wake and supervisor to recovery, survey and take client | Keep claim identity, launch snapshot, journal pointers and log location to match processes to current sorties |
| `turn-*.log`, `cron-progress.json`, `progress.json` | Launcher and sampler to member survey and stall check | Current CPU, log size and HEAD are observable locally, their history is not |
| `cron-cursor`, `cron-limit-*` | Wake to next wake | Keep rotation position and the local [one-hour pause](../../crates/ac-worker/src/worker/cron_limit.rs#record) after a typed refusal, separate for agy's Gemini and other models |
| `saved/*` | Slot release to local Git recovery | Save the staged snapshot before distinct worktree changes, excluding untracked `.worker` |
| `worker.json`, `agent`, `entered`, `status`, `exit`, `exit-refusals` | Window and entry commands to pass, reclamation and survey | Recheck live panes and processes, retain start inputs, pre-take assignment and exit evidence |
| `free-limit.json`, `free-limit.lock`, `trust-question.json`, `trust-asked` | Limit recovery and trust alerts to the next pass | Keep pending transactions for uncertain replies |
| `worker-resume.sqlite`, `worker-rotation.sqlite`, `worker-runs.json` | Launchers, rotation and operator to resume, peer and history | The journal supplies takes, while reservations, attempt counts, rotation and manual annotations stay local |
| `worker-agents.json`, `AC_WORKER_AGENTS`, `AC_WORKER_PROFILE_<CLI>`, `machine.json`, `AC_WORKER_LOADAVG_FILE` | Operator to machine survey and admission | Local CLI configuration, machine identity and load source cannot be reconstructed from a take |
| `AC_WORKER_PI`, `AC_PI_MODEL`, `AC_WORKER_CONCURRENCY_PI`, `AC_PI_CREDENTIAL_SOCKET`, `OPENGATEWAY_API_KEY` | Launcher to Pi and its credential provider | These describe a local process and its access, never task ownership |
| `worker-launch.lock`, `worker-resume.lock` | Launchers and supervisor ticks | Serialize local launch and recovery while the journal arbitrates takes across hosts |
| `worker-local.json`, `worker-peers.json`, `worker-*-overlord.json` | Machine surveys to admission and board | Refresh machine observations at their source |
| `AC_SLOTS`, `AC_SLOT_COUNT`, `AC_SLOT_MEGABYTES`, `state.json`, `lock`, `cron.lock`, `trust.json` | Operator, slot commands and wake to local starters | Keep local capacity, claim generations, serialization and trust |
| `AC_STORE`, `AC_REPOSITORIES`, `AC_OVERLORD`, `AC_WORKSPACE_ENDPOINT`, `AC_SESSION_CREDENTIAL`, `AC_REPLY_KEY`, store locks and retained credentials | Operator and launchers to workspace client and recovery | Keep machine paths, endpoints, access, replay keys and unresolved operations |

## Rule placement

| Rule | Lives in | Why a model cannot hold it | Remaining test |
|---|---|---|---|
| Each claim or resume advances generation | Lean | [Journal](../../crates/ac-journal/src/journal/spec/Contract.lean) proves `two_claims_cannot_share_a_generation` and `two_resumes_cannot_share_a_generation` | Generated transition comparison |
| Concurrent grants remain unique | TLA+ | [Journal](../../crates/ac-journal/src/journal/spec/Journal.tla) checks `SingleGeneration` with two actors and limit 2 | TLC |
| Coverage, continuation and release | Lean | [Observation](../../crates/ac-worker/src/worker/spec/Worker/Observation.lean) defines `cron_covers_exact`, `cron_quiet_exact` and `cron_release_exact` | Generated guard comparison |
| Start only with a current sortie | Handwritten | HTTP delivery and process creation can fail independently | `worker_resume_test` races two wakes and `cron_orphan` interrupts a turn |
| Match an observed process to a sortie | Handwritten | Local process lifetime and request keys cross the model boundary | `wake_files` checks key replay and `cron_recovery` checks missing and surviving processes |
| Preserve work only under the current slot claim | Handwritten | Git and the slot lock are machine resources | `slot_reuse_tests` checks a stale token and `cron_recovery` checks the saved branch |

## Recommendation

Keep the journal authoritative and use the [coverage rules](<Cron Wake.md#what-a-live-slot-covers>) when a process may still be working.
Keep the window launcher and its pre-take assignment until real wakes run on both Linux and macOS.

## Acceptance

After a lost take reply, the next wake must continue the committed sortie once the slot is quiet.
After a rejection the old sortie must not block a new generation.
Check the saved branch contents and the free slot after interruption, and verify that no local recovery branch is pushed.
Both product and test line counts must fall while the model and process checks pass.

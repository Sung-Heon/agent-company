---
profile: design
---

A ready task can stay untouched because a machine file still names a finished worker, and the
commander and main cannot tell which record to believe. This design gives one answer: the
workspace journal owns who holds a task, while each machine reports only what it can observe. The
consumer is the commander reading the board and the workers and main that act on it.

## Existing practice

`ac worker start`/`pass` and the cron wake already use the journal's fenced `take` for authority,
but they also keep local task names in slot files and reconcile them on every read. The legacy
runtime (`~/.cache/ceal-orchestration`) and ceal (`~/codes/ceal`) were searched for
`worker.json`, `cron-wake*`, `progress.json` and a cross-machine task owner; no such ownership
record or reconciliation design was found. Ceal's host state and progress files are local process
records, which supports keeping process evidence local rather than duplicating task ownership.
The [Cron Wake](<Cron Wake.md>) design and [Worker Contract](<../../crates/ac-worker/src/worker/Worker Contract.md>)
are the existing mechanisms reused here.

## Comparison

| Option | Capability and tradeoffs | Evidence |
|---|---|---|
| Server journal owns task/sortie; a slot marker names only the local process and its current journal pointer (proposal) | One take per generation, no local replay after disconnect, and a stale file cannot hold work. Needs a take-before-launch wake and a server-visible pointer for each turn. | `journal/operations.rs` fences `Claim` with `Expected`; `cron_covers_exact` and `cron_quiet_exact` already decide coverage from observed slots; `cron_recovery` and `slot_reuse` tests exercise dead and live markers. |
| Keep `cron-wake.tasks` and `cron-member.json` and reconcile them with the journal on every read | No protocol change, but every reader must understand every historical file and a lost reply still has two answers. This is the present defect. | The incident in task `ws-a16e-record-1226-task` (#1365) left a refused task's name in slots 7 and 8, which skipped a ready task 86 times. |
| Replicate the controller journal into each machine's local database and elect owners there | Reads stay local, but it adds a second consensus/ownership protocol, exactly what the journal's generation fence already prevents. | [State Ownership](<../adr/State Ownership.md>) keeps one controller and says Git or filesystem synchronization is not a multi-host ownership protocol. |

## Smaller alternative

Considered: delete only `cron-wake.tasks` and keep `cron-member.json` for the member display.
Dropped because the member file is the same duplicate ownership in another form; the member view already validates its task and sortie against the journal, so both files can go together with the local cursor, offer and limit files.

## Rule placement

| Rule | Lives in | Why a model cannot hold it | Remaining test |
|---|---|---|---|
| Only the current `Expected` takes a task; a second take in one generation is refused | Lean | | `journal/operations.rs` and the `Worker.lean` transition tests. |
| Which stopped sorties a live or unknown slot covers (`cron_covers_exact`, `cron_quiet_exact`) | Lean | | `cron_recovery` tests for a live marker, an ended process, and an unknown marker. |
| The wake takes before it launches and records the returned sortie in the process marker | Handwritten | HTTP, process spawn and the local marker are outside the model | `cron_orphan` checks the take, the marker and that a second wake cannot take the same generation. |
| Request-key prefixes identify a turn's journal sorties | Handwritten | The prefix is a stable hash of the local owner; the journal stores the key | `wake_files` tests replay stability and the 96-byte limit. |
| Unsaved work is committed to a named local branch before the slot is released | Handwritten | Git and the machine's filesystem are outside the model | `cron_recovery` dirty-slot test checks the branch bytes and the free slot. |

## Recommendation

Adopt the proposal and keep the journal as the only task owner. The wake takes the selected task,
writes the returned sortie in `cron-wake.json`, and starts the CLI with that sortie; local scheduling
files that only counted offers, remembered a cursor or cached a limit are removed with their tests.
Unsaved work is preserved in a `saved/*` branch that is never pushed, so the slot can be reused.
Reconsider the local pointer if the journal gains a first-class machine/slot field for a sortie;
then the marker can drop `handed` and `sortie` too.

## Acceptance

A task whose old slot marker names a finished worker is offered again, while a live turn's task is
not offered to a second worker. `ac workspace task` shows the same current sortie that the wake
marker names. After a turn is killed with uncommitted and untracked files, `ac slot list` shows the
slot free and `git branch --list 'saved/*'` names a branch containing exactly those files (apart
from `.worker`); nothing is pushed. `cargo xtask verify` passes and the product and test line totals
are lower than the base.

## Authority

- The server journal owns task phase, current sortie, sortie owner and reports. A take is fenced by
  `Expected {mission_revision, revision, generation}` in `journal/operations.rs`, so a second take
  of the same generation cannot succeed. `Worker.lean` and the generated Rust own that transition.
- A machine owns only what the server cannot know: live processes and process groups, pane/window
  identity, boot and start time, uncommitted and unreferenced files, and observations sampled over
  time. These are read when needed and never decide task ownership by themselves.
- A local pointer to a server sortie is allowed while it names the exact sortie and the server still
  has it as current. A local task name that can outlive the server's decision is not.

## Inventory

`SLOT` is one `$AC_SLOTS/N`; `TREE` is `SLOT/tree`; `CTRL` is `TREE/.worker/.ac` (the legacy
fallback is `TREE/.worker`). `STATE` is the cron state directory, `STORE` the workspace store,
`J` the server journal, `L` live machine observation, and `N` neither. Sizes are physical lines of
the product/test files that name the record; they are a blast-radius index, not a patch estimate.

| Record | Writer and readers | Derivable? | Decision |
|---|---|---|---|
| `SLOT/cron-wake.json` | `cron_recovery::starting` writes token, owner, boot/start, phase, handed task/sortie, actor, log; recovery, members and holdings read it | token/owner from slot; handed task/sortie from `J`; boot/start/process from `L`; launch snapshot `N` | Keep as the process marker. `handed` and `sortie` are pointers validated against `J`; a stale marker names nothing. |
| `SLOT/cron-wake.tasks` | `wake_files::mark` appended `-task` before apply and `+task` on refusal; recovery read it | accepted takes are `J`; a pre-send intent is not ownership | Delete. The wake takes before it launches, so no turn writes its own ownership. |
| `SLOT/cron-member.json` | `wake_files::bind` wrote `{claim,task,sortie}` after take/report/wait; members read it | `J` holds the current sortie; the process marker holds its pointer | Delete. Members read the marker and the journal. |
| `SLOT/cron-wake.group` | `cron_recovery::supervise` writes the supervisor PID; recovery and members read it | `L` while alive; `N` after exit/reboot | Keep as the process-group observation. |
| `SLOT/cron-progress.json` | `progress::sample` writes it; stall/member reads use it | current CPU/log/HEAD from `L`; sample history `N` | Keep as an observation cache, never as task ownership. |
| `CTRL/worker.json` | `window` writes agent, task, pane, pid, cwd, account and start fields; `enter` updates entry fields; start/pass/holdings/members read it | task and assignment from `J` thread/current sortie; pane/pid/cwd/agent from `L`; account/start inputs `N` | Keep the process/start record. Its `task` is the pane's pre-take assignment until starts carry a server reservation; cron holdings are checked against the journal and live processes instead. |
| `CTRL/agent`, `entered`, `status`, `exit`, `exit-refusals` | `enter`, `window`, `pass` and `reclaim` write them; pass/peer/members read them | pids/liveness from `L`; final exit status and refusal count `N` | Keep. They describe the local process and its exit, not who owns a task. |
| `CTRL/progress.json` | pane progress sampling writes it; members and stall reads use it | current evidence from `L`; history/baseline `N` | Keep as an observation cache, never as task ownership. |
| `CTRL/free-limit.json`, `free-limit.lock` | `limit_recovery` records a typed 429 episode, board reconciliation and uncertain retry | current quota from `L`; recovery transaction `N` | Keep. It is a local recovery transaction, not a work assignment. |
| `CTRL/trust-question.json`, `trust-asked` | trust alert/peer trust writes them | an accepted question is server-side; an unsent/uncertain request is `N` | Keep for replay. |
| `STATE/turn-*.log` | `run_bounded` writes turn output; progress reads it | historical output `N` | Keep. It is evidence for a person, not a task holder. |
| `STATE/cron-cursor` | cron tick writes the CLI/stopped-work rotation index | scheduling position `N` | Keep. It rotates CLIs and stopped tasks so one does not starve the rest; it never decides task ownership. |
| `STATE/cron-offered-*` | removed local retry counter | `N` | Delete with its readers: the journal's acknowledgements and `cron-cursor` rotation carry the current state without a second offer ledger. |
| `STATE/cron-limit-*` | removed local typed-limit deadline | `N` | Delete with its readers: fresh quota and `cron-cursor` rotation already choose the next CLI without a second limit ledger. |
| `STORE/worker-resume.sqlite` | `ledger` writes `attempts`, `peer_starts`, `seat_starts`, `seat_state`; holdings/resume/peer/history read them | registered sessions and current takes are `J`; attempt counters and unstarted reservations are `N` | Keep as local start coordination. Reservations are not task holds; the journal decides after a take. |
| `STORE/worker-rotation.sqlite` | rotation writes its cursor; history writes `worker_runs` | cursor `N`; registered work `J` | Keep. |
| `STORE/worker-runs.json` | operator writes host/agent/session/task/test annotations; history reads them | automatic sessions `J`; manual test marks `N` | Keep as operator input, never as a holder. |
| `STORE/worker-local.json`, `worker-peers.json`, `worker-*-overlord.json` | machine survey writes/reads them | fresh survey `L`; `J` does not hold them | Keep as machine observations. |
| `AC_SLOTS/state.json`, `lock`, `trust.json` | slot inventory, claim lock and machine consent | claim generation/inventory `N`; process liveness `L` | Keep. Slot ownership is machine-local capacity, not task ownership. |
| `STORE/*.lock`, `credentials/*.retained` | launch/resume/seat/sweep coordination | `N/A` or uncertain-reply marker | Keep for serialization and recovery. |

Configuration names follow the same rule. `AC_CRON_TASKS` and `AC_CRON_MEMBER` named local
ownership copies and are removed. `AC_CRON_OWNER` names only the local turn marker whose task
pointer is checked against the journal. `AC_SLOTS`, `AC_SLOT_COUNT`, `AC_STORE`,
`AC_REPOSITORIES`, `AC_OVERLORD`, `AC_WORKER_*`, `AC_CRON_TEST_*`, `AC_PERF_*`, `AC_LANDING_*`,
`AC_REPLY_KEY`, `AC_SESSION_CREDENTIAL`, `AC_ORIGIN`, `AC_WORKSPACE_ENDPOINT`, `AC_BIND`,
`AC_COMMANDER_LOGIN`, `AC_MCP_*`, `AC_VIEW_WAIT_MS`, `AC_LOOK_WEB_DIR`, `AC_SETTINGS` and the
remaining operator/test settings stay with their owners; none of them is a second task ledger.

## First deletion

The first slice removes the two cron ownership copies, `cron-wake.tasks` and `cron-member.json`,
together with the local offer counter (`cron-offered-*`), typed-limit deadline (`cron-limit-*`)
and separate handed pointer, and the code and tests that reconciled them. The wake takes the selected task
through the ordinary `take` operation before it launches the CLI, records the returned sortie in
its process marker, and tells the member to continue that sortie. A turn that needs a different
task is refused by the same journal fence as any other take. Thus a lost reply, a dead process or
a disconnected machine is resolved by reading the journal again, not by replaying a local task
list.

The second slice is the unsaved-work handoff. When a cron turn ends, the slot is released only
after any uncommitted or unreferenced work has been written to a named local Git branch in that
machine's repository (`saved/<task>-<token>-<time>`). The branch is never pushed. The slot then
returns to the pool; if preservation fails, the slot stays held and the work is untouched.

## Verification

The existing model already proves the ownership rule this design relies on:

- `Worker.lean` / `journal/operations.rs`: `Claim` requires the current `Expected`, and
  `transition` rejects a stale generation or revision. A second worker cannot hold the same task
  in one generation.
- `cron_covers_exact` and `cron_quiet_exact` in `ac-worker/src/worker/spec`: generated Rust decides
  which stopped sorties a live/unknown slot covers and when a wake may continue one.
- `cron_hold_exact`, `cron_admit_exact`, `cron_release_exact`: process observation and release stay
  separate from task ownership.

Boundary evidence for this slice:

- `cron_recovery` tests: a live turn covers its recorded sortie, a marker with no journal pointer
  covers every task until its process ends, a later unprefixed take stays covered for the
  twenty-minute fresh bound, an ended turn covers none, an unreadable marker is `unknown`, and a
  dirty tree is preserved rather than discarded.
- `cron_orphan` / `slot_reuse` tests: a wake takes before launch, a second wake cannot take the
  same generation, a cut-off turn is continued from its recorded sortie, and a stale marker does
  not hold a ready task.
- `wake_files` tests: request keys carry the local turn prefix, a replay of the same request keeps
  the same key, and no task file or member binding is written.
- `slots` tests: the local preservation branch contains uncommitted and untracked files, excludes
  `.worker`, and is never pushed; a failed preservation leaves the slot held.

The remaining deletion is deliberate, not a claim of completion: pane workers still carry their
assigned task in `worker.json` for start/follow and for the pre-take hold, peer starts still use
the local reservation ledger, and the old window launcher stays until the cron path has been
observed on the Linux host and the Mac. Cron holds are the exception: the marker names a task only
while its process may be alive, and the server's current sortie is checked before a board hold is
shown. The next slice moves the pane pre-take assignment into a server reservation so `worker.json`
can lose `task` too.
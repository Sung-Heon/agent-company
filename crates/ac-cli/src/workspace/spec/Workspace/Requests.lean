/-! Request replay and guarded reading edits. Emitted from
`Workspace.lean`; the store replays identical bytes itself, names the fields that differ
otherwise, and this rule decides. -/
namespace AcWorkspace

/-- A key whose stored bytes differ from the new request replays only a question, when both are
questions, from the same request-level fields such as the actor the credential proved, and when
the only command fields that differ (`command`) are what the ask read: the basis and the stale
question it chose to replace, which a retry after an answer or a new message reads again. The
text, alternatives, respondent, evidence, subject and conversation are the decision itself. -/
def replays (question : Bool) (request command : List String) : Bool :=
  question && request.isEmpty && command.all fun field => field == "basis" || field == "supersedes"

theorem a_key_replays_exactly_a_question_that_only_read_again
    (question : Bool) (request command : List String) :
    replays question request command = true ↔
      question = true ∧ request = [] ∧ ∀ field ∈ command, field = "basis" ∨ field = "supersedes" := by simp [replays, and_assoc]

theorem a_changed_decision_never_replays (question : Bool) (request command : List String)
    (field : String) (changed : field ∈ command) (decided : field ≠ "basis" ∧ field ≠ "supersedes") :
    replays question request command = false := by grind [AcWorkspace.replays]

/-- A partial removal does not advance the report. Only removal of this subject
    invalidates a single-subject edit. Other subjects come from the writer's transaction. -/
def editReading (sameReporter : Bool) (seen current : Option Nat) (listed present : Bool) : Bool :=
  sameReporter && (seen == current) && (listed == present)

theorem edit_after_retractions (reporter : Bool) (seen current : Option Nat)
    (subject : String) (rows removed : List String) :
    editReading reporter seen current (rows.contains subject)
      ((rows.filter fun s => !removed.contains s).contains subject) = true ↔
    reporter = true ∧ seen = current ∧ (subject ∈ rows → subject ∉ removed) := by grind [AcWorkspace.editReading]

/-- Replies and resolutions belong to the holder at the time of the response. -/
def responder (followsMain bound assigned : Bool) : Bool := if followsMain then bound else assigned
theorem responder_exactly (followsMain bound assigned : Bool) :
    responder followsMain bound assigned = true ↔ (followsMain = true ∧ bound = true) ∨ (followsMain = false ∧ assigned = true) := by grind [AcWorkspace.responder]

/-- How a message stands against what has been adopted and interpreted so far. -/
inductive Mark where
  | uncovered | recent | covered
  deriving Repr, DecidableEq

/-- `adopted` and `interpreted` count the messages the adopted knowledge and the latest
interpretation read; `index` is the message's place in its conversation from zero. -/
def mark (adopted interpreted : Option Nat) (index : Nat) : Mark :=
  if adopted.any (· ≤ index) then .uncovered
  else if interpreted.any (· ≤ index) then .recent
  else .covered

theorem a_message_is_uncovered_exactly_from_the_count_adoption_read (adopted interpreted : Option Nat)
    (index : Nat) :
    mark adopted interpreted index = .uncovered ↔ ∃ count, adopted = some count ∧ count ≤ index := by
  cases adopted <;> cases interpreted <;> simp [mark] <;> (repeat' split) <;> simp_all <;> omega

theorem a_message_is_recent_exactly_within_adoption_and_from_the_count_interpreted
    (adopted interpreted : Option Nat) (index : Nat) :
    mark adopted interpreted index = .recent ↔
      (∀ count, adopted = some count → index < count) ∧
        ∃ count, interpreted = some count ∧ count ≤ index := by
  cases adopted <;> cases interpreted <;> simp [mark] <;> (repeat' split) <;> simp_all <;> omega

/-- Whether a comment may name a report: only when it names one, that report exists, and it
belongs to the same work the comment's conversation is about. An unbound comment is allowed. -/
def reportBound (hasReport found sameWork : Bool) : Bool :=
  !hasReport || (found && sameWork)

theorem an_unbound_comment_is_always_allowed (found sameWork : Bool) :
    reportBound false found sameWork = true := by simp [reportBound]

theorem a_named_report_binds_exactly_with_an_existing_same_work_report
    (found sameWork : Bool) :
    reportBound true found sameWork = (found && sameWork) := by simp [reportBound]

end AcWorkspace

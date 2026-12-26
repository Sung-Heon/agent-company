import Emit
open AcJournal

def artifacts : List (String × String) := [
  ("crates/ac-journal/src/journal/generated.rs", rustSource),
  ("crates/ac-journal/src/journal/spec/generated/JournalRules.tla", tlaSource)]

def main (args : List String) : IO UInt32 := do
  match args with
  | ["generate"] => Translate.generate artifacts
  | ["check-generated"] => Translate.checkGenerated artifacts
  | ["cases"] =>
    (← IO.getStdout).putStrLn (← IO.ofExcept (Translate.casesJson [("journal", translated)])).compress
    return 0
  | _ =>
    (← IO.getStderr).putStrLn "usage: journalspec generate | check-generated | cases"
    return 2

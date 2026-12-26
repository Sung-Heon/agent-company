import Threads
import Lean
open AcThreads

def main (args : List String) : IO UInt32 := do
  match args with
  | ["generate"] => Translate.generate outputs
  | ["check-generated"] => Translate.checkGenerated outputs
  | ["cases"] =>
    (← IO.getStdout).putStrLn (← IO.ofExcept (Translate.casesJson [("threads", AcWorkspace.rules), ("promise", AcPromise.rules),
      ("wiki", AcPublication.rules), ("compose", AcCompose.rules), ("repository", AcRepository.rules)])).compress
    return 0
  | _ =>
    (← IO.getStderr).putStrLn "usage: threadspec generate | check-generated | cases"
    return 2

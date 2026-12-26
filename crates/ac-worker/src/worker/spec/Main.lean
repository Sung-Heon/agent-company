import Worker
import Lean
open AcWorker (outputs)

def main (args : List String) : IO UInt32 := do
  match args with
  | ["generate"] => Translate.generate outputs
  | ["check-generated"] => Translate.checkGenerated outputs
  | ["cases"] =>
    (← IO.getStdout).putStrLn (← IO.ofExcept (Translate.casesJson [("worker", AcWorker.rules), ("rotation", AcRotation.rules)])).compress
    return 0
  | _ =>
    (← IO.getStderr).putStrLn "usage: workerspec generate | check-generated | cases"
    return 2

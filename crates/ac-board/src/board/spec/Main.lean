import Board
import Lean
open AcBoard

def main (args : List String) : IO UInt32 := do
  match args with
  | ["generate"] => Translate.generate outputs
  | ["check-generated"] => Translate.checkGenerated outputs
  | ["cases"] =>
    (← IO.getStdout).putStrLn (← IO.ofExcept (Translate.casesJson [("board", rules)])).compress
    return 0
  | _ =>
    (← IO.getStderr).putStrLn "usage: boardspec generate | check-generated | cases"
    return 2

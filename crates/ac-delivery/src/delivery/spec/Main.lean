import Delivery
import Delivery.Receipt
import Lean
open AcDelivery

def main (args : List String) : IO UInt32 := do
  let print := fun modules => do
    (← IO.getStdout).putStrLn (← IO.ofExcept (Translate.casesJson modules)).compress
    return 0
  match args with
  | ["generate"] => Translate.generate outputs
  | ["check-generated"] => Translate.checkGenerated outputs
  | ["cases"] => print [("delivery", rules)]
  | ["receipt-cases"] => print [("receipt", receiptModule)]
  | _ =>
    (← IO.getStderr).putStrLn "usage: deliveryspec generate | check-generated | cases | receipt-cases"
    return 2

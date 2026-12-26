import Workspace
import Publication
import Delivery
import Delivery.Receipt
import Provider
import Board
import Worker
import Landing
import Rotation
import Compose
import Repository
import Promise
import Concepts.Map
import Lean
open Lean

def outputs : List (String × String) := [
  ("crates/ac-cli/src/workspace/generated.rs", AcWorkspace.rustSource),
  ("crates/ac-cli/src/workspace/promise_generated.rs", AcPromise.rustSource),
  ("crates/ac-agents/src/provider/generated.rs", AcProvider.rustSource),
  ("crates/ac-cli/src/workspace/board/generated.rs", AcBoard.rustSource),
  ("crates/ac-cli/src/workspace/repositories/generated.rs", AcRepository.rustSource),
  ("web/src/repository.generated.ts", AcRepository.tsSource),
  ("web/src/input-status.generated.ts", AcDelivery.tsSource),
  ("web/src/board.generated.ts", AcBoard.tsSource),
  ("crates/ac-cli/src/workspace/wiki/generated.rs", AcPublication.rustSource),
  ("crates/ac-cli/src/workspace/delivery/generated.rs", AcDelivery.rustSource),
  ("crates/ac-cli/src/workspace/worker/generated.rs", AcWorker.rustSource),
  ("crates/ac-cli/src/workspace/landing/generated.rs", AcLanding.rustSource),
  ("crates/ac-cli/src/workspace/worker/rotation_generated.rs", AcRotation.rustSource),
  ("crates/ac-cli/src/workspace/drafts/generated.rs", AcCompose.rustSource),
  ("web/src/compose.generated.ts", AcCompose.tsSource),
  ("crates/ac-cli/src/workspace/spec/generated/ReceiptRules.tla", AcCompose.tlaSource),
  ("crates/ac-cli/src/workspace/spec/generated/PublicationRules.tla", AcPublication.tlaSource),
  ("docs/Concept Map.md", AcConcepts.mapSource),
  ("crates/ac-docs/src/company/concepts_generated.rs", AcConcepts.conceptsRust)]

def artifacts : List (String × String) :=
  let path := "crates/ac-docs/src/docs/outputs_generated.rs"
  let paths := (toJson (path :: outputs.map Prod.fst)).compress
  (path, "// Generated from workspace/spec/Main.lean.\n#[rustfmt::skip]\npub const OUTPUTS: &[&str] = &" ++ paths ++ ";\n") :: outputs

def main (args : List String) : IO UInt32 := do
  match args with
  | ["generate"] => Translate.generate artifacts
  | ["check-generated"] => Translate.checkGenerated artifacts
  | ["cases"] =>
    (← IO.getStdout).putStrLn (← IO.ofExcept (Translate.casesJson [("board", AcBoard.rules), ("workspace", AcWorkspace.rules), ("promise", AcPromise.rules),
      ("delivery", AcDelivery.rules), ("wiki", AcPublication.rules), ("worker", AcWorker.rules), ("landing", AcLanding.rules), ("rotation", AcRotation.rules), ("compose", AcCompose.rules), ("repository", AcRepository.rules)])).compress
    return 0
  | ["receipt-cases"] =>
    (← IO.getStdout).putStrLn (← IO.ofExcept (Translate.casesJson [("receipt", AcDelivery.receiptModule)])).compress
    return 0
  | _ =>
    (← IO.getStderr).putStrLn "usage: workspacespec generate | check-generated | cases | receipt-cases"
    return 2

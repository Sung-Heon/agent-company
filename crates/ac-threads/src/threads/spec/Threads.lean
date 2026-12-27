import Workspace
import Publication
import Compose
import Repository
import Promise
namespace AcThreads

def outputs : List (String × String) := [
  ("crates/ac-threads/src/threads/generated.rs", AcWorkspace.rustSource),
  ("crates/ac-threads/src/threads/command_generated.rs", AcWorkspace.rustCommandSource),
  ("crates/ac-threads/src/threads/promise_generated.rs", AcPromise.rustSource),
  ("crates/ac-threads/src/threads/repositories/generated.rs", AcRepository.rustSource),
  ("web/src/threads/repository.generated.ts", AcRepository.tsSource),
  ("crates/ac-threads/src/threads/wiki/generated.rs", AcPublication.rustSource),
  ("crates/ac-threads/src/threads/drafts/generated.rs", AcCompose.rustSource),
  ("web/src/threads/compose.generated.ts", AcCompose.tsSource),
  ("crates/ac-threads/src/threads/spec/generated/ReceiptRules.tla", AcCompose.tlaSource),
  ("crates/ac-threads/src/threads/spec/generated/PublicationRules.tla", AcPublication.tlaSource)]

end AcThreads

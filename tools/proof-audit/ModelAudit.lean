import Audit

/-!
CI only, for fresh local artifacts. Reuse the artifact auditor's independent
kernel replay, including for modules without named theorems. Additionally
check the union of the dependencies of *all* logical declarations. Reading
the actual type and value here avoids trusting an axiom cache in the input.
-/
open Lean VesperProofAudit

namespace VesperModelAudit

/-- The replay environment contains one entry per name. Importing two modules
may merge theorem headers with different bodies, or let a theorem subsume an
axiom. Check the declarations in each original module before reporting its
coverage. Read the private part for a split module, as the full importer does. -/
private def readOriginal (root : System.FilePath) (name : Name) : IO ModuleData := do
  let path ← IO.FS.realPath (modToFilePath root name "olean")
  unless within root path do fail s!"artifact escaped its root: {name}"
  let (data, _) ← readModuleData path
  unless data.isModule do return data
  let server ← IO.FS.realPath (OLeanLevel.server.adjustFileName path)
  let full ← IO.FS.realPath (OLeanLevel.private.adjustFileName path)
  unless within root server && within root full do
    fail s!"split artifact escaped its root: {name}"
  let parts ← readModuleDataParts #[path, server, full]
  let some (privateData, _) := parts[OLeanLevel.private.ctorIdx]? |
    fail s!"missing private artifact data: {name}"
  return privateData

/-- Independent elaborations of an equation theorem can refer to their own
module-private helpers. Compare these expressions with only the private
prefix erased. Keep a private tag distinct from all public names. This
comparison is a filter only. The kernel receives the untouched proof term. -/
private def privateShape (e : Expr) : Expr :=
  e.replace fun
    | .const n levels =>
      (privateToUserName? n).map fun user =>
        mkConst (mkPrivateNameCore .anonymous user) levels
    | _ => none

private def checkAlternate (replayed : Environment) (mod : Name) (index : Nat)
    (raw checked : ConstantInfo) : IO (Json × NameSet) := do
  let changed := s!"import changed declaration in {mod}: {raw.name}"
  let .thmInfo original := raw | fail changed
  let .thmInfo canonical := checked | fail changed
  unless original.toConstantVal == canonical.toConstantVal &&
      original.all == canonical.all && original.all.contains original.name &&
      original.all.length == (NameSet.ofList original.all).size &&
      privateShape original.value == privateShape canonical.value do
    fail changed
  let env := replayed.toKernelEnv
  let deps ← CheckedKernelReplay.references raw
  for dep in deps do
    let some info := env.find? dep | fail s!"unresolved alternate proof dependency: {dep}"
    if dep == original.name || info.isUnsafe || info.isPartial then
      fail s!"invalid alternate proof dependency: {dep}"
  -- Check each alias against the original replay, so that no synthetic
  -- declaration can become a premise of a later proof.
  let alias := Name.num `VesperModelAudit.ProofAlias index
  if (env.find? alias).isSome then fail s!"proof alias name collision: {alias}"
  let copy : TheoremVal := {original with name := alias, all := [alias]}
  unless copy.type == original.type && copy.levelParams == original.levelParams &&
      copy.value == original.value do fail s!"changed proof alias: {alias}"
  let .ok extended := env.addDeclCore 0 0 (.thmDecl copy) none |
    fail s!"kernel rejected alternate proof {original.name} from {mod}"
  let some actual := extended.find? alias | fail s!"missing checked proof alias: {alias}"
  unless sameInfo actual (.thmInfo copy) do fail s!"kernel changed proof alias: {alias}"
  return (Json.mkObj [
    ("name", toJson alias.toString),
    ("source_module", toJson mod.toString),
    ("original_name", toJson original.name.toString),
    ("original_group", toJson (original.all.map Name.toString))], deps)

private def checkOriginals (root : System.FilePath) (replayed : Environment)
    (additions : Std.HashMap Name ConstantInfo) (modules : NameSet) :
    IO (Array (Json × NameSet) × NameSet × Array Json) := do
  let mut seen : NameHashSet := {}
  let mut aliases := #[]
  let mut dependencies : NameSet := {}
  let mut inventory := #[]
  for mod in modules do
    let data ← readOriginal root mod
    let mut theorems : Array Name := #[]
    let mut companions : Array Name := #[]
    unless data.constNames.size == data.constants.size do
      fail s!"inconsistent declaration inventory in {mod}"
    for name in data.constNames, raw in data.constants do
      unless name == raw.name do fail s!"mismatched declaration name {name} in {mod}"
      if let .axiomInfo _ := raw then fail s!"axiom declared by {mod}: {name}"
      -- A definition cannot be coalesced by Lean's importer. The artifact
      -- auditor has already validated the full mutual group of each partial
      -- compiler companion, excluding it from the logical replay environment.
      if raw.isPartial then
        let .str owner "_unsafe_rec" := name | fail s!"unexpected partial declaration in {mod}: {name}"
        unless additions.contains owner && !additions.contains name do
          fail s!"unmatched recursion companion in {mod}: {name}"
        companions := companions.push name
        continue
      let some checked := additions[name]? | fail s!"missing original declaration in {mod}: {name}"
      unless sameInfo raw checked do
        let (record, deps) ← checkAlternate replayed mod aliases.size raw checked
        aliases := aliases.push (record, deps)
        dependencies := dependencies ++ deps
      seen := seen.insert name
      if let .thmInfo _ := raw then theorems := theorems.push name
    -- Retain original ownership even when imports coalesce an equation.
    -- The same name may occur in two modules or in several root reports.
    inventory := inventory.push <| Json.mkObj [
      ("module", toJson mod.toString),
      ("logical_declarations", toJson (data.constants.size - companions.size)),
      ("compiler_companions", toJson <| (companions.qsort Name.lt).map Name.toString),
      ("theorems", toJson <| (theorems.qsort Name.lt).map Name.toString)]
  unless seen.size == additions.size do fail "incomplete original declaration inventory"
  return (aliases, dependencies, inventory)

/-- Propagate one axiom back over the edges of the checked declarations.
Mutual definitions and recursors can form cycles. Insert each user once. -/
private def dependentNames (users : Std.HashMap Name (List Name)) (bound : Nat)
    (axiomName : Name) : IO NameHashSet := do
  let mut todo := #[axiomName]
  let mut reached := ({} : NameHashSet).insert axiomName
  for _ in [:bound] do
    if todo.isEmpty then break
    let name := todo.back!
    todo := todo.pop
    for user in users.getD name [] do
      unless reached.contains user do
        reached := reached.insert user
        todo := todo.push user
  unless todo.isEmpty do fail s!"incomplete reverse traversal for {axiomName}"
  return reached

def inspectAll (root : System.FilePath) (moduleName : Name) (replayed : Environment)
    (additions : Std.HashMap Name ConstantInfo) (modules : NameSet) : IO Unit := do
  let (aliases, dependencies, inventory) ← checkOriginals root replayed additions modules
  let mut todo := #[]
  let mut seen : NameHashSet := {}
  let mut axioms : NameSet := {}
  let reporting := (← IO.getEnv "VESPER_AUDIT_REPORT").isSome
  let mut users : Std.HashMap Name (List Name) := {}
  for (name, info) in additions.toList do
    if let .axiomInfo _ := info then
      fail s!"axiom declared by the artifact: {name}"
    todo := todo.push name
    seen := seen.insert name
  for dep in dependencies do
    unless seen.contains dep do
      todo := todo.push dep
      seen := seen.insert dep
  -- Each name enters the work list at most once. Reject dangling references.
  let bound := replayed.constants.fold (fun n _ _ => n + 1) (0 : Nat)
  for _ in [:bound] do
    if todo.isEmpty then break
    let name := todo.back!
    todo := todo.pop
    let some info := replayed.toKernelEnv.find? name | fail s!"unresolved constant {name}"
    if let .axiomInfo _ := info then
      unless #[`propext, `Classical.choice, `Quot.sound].contains name do
        fail s!"unapproved axiom {name} reachable from {moduleName}"
      axioms := axioms.insert name
    for dep in ← CheckedKernelReplay.references info do
      if reporting then users := users.insert dep (name :: users.getD dep [])
      unless seen.contains dep do
        todo := todo.push dep
        seen := seen.insert dep
  unless todo.isEmpty do fail "incomplete axiom traversal"
  IO.println s!"checked {moduleName}: {additions.size} declarations, {aliases.size} proof aliases, axioms {axioms.toList}"
  for name in modules do IO.println s!"module {name}"
  if reporting then
    let mut theorems : Array Name := #[]
    for (name, info) in additions.toList do
      if let .thmInfo _ := info then theorems := theorems.push name
    let mut reach := #[]
    for ax in axioms do
      reach := reach.push (ax.toString, ← dependentNames users seen.size ax)
    let assumptions := fun (uses : NameHashSet → Bool) =>
      toJson ((reach.filter (fun (_, names) => uses names)).map Prod.fst)
    let mut byTheorem := #[]
    for name in theorems do
      byTheorem := byTheorem.push (name.toString, assumptions (·.contains name))
    -- An alternate proof can refer to different private helpers. Its
    -- dependencies must come from its own term, even with an equal type.
    let aliasRows := aliases.map fun (record, deps) =>
      record.setObjVal! "axioms" (assumptions fun names => deps.toList.any names.contains)
    let row := Json.mkObj [
      ("root", toJson moduleName.toString),
      ("modules", toJson <| modules.toArray.map Name.toString),
      ("originals", Json.arr inventory),
      ("checked_constants", toJson additions.size),
      ("proof_alias_count", toJson aliases.size),
      ("proof_aliases", Json.arr aliasRows),
      ("theorem_axioms", Json.mkObj byTheorem.toList),
      ("axioms", toJson <| axioms.toArray.map Name.toString),
      ("theorems", toJson <| (theorems.qsort Name.lt).map Name.toString)]
    IO.println row.compress

def checkAll (root : System.FilePath) (moduleName : Name) : IO Unit := do
  -- Resolve the library of this Lean process, independent of ambient PATH.
  let toolchain ← getBuildDir
  discard <| auditWithInspection
    { root, moduleName, toolchainPrefix := toolchain, theorems := #[], expectedTypes := #[] }
    (inspectAll root moduleName)

end VesperModelAudit

def runModelAudit : IO Unit := do
  let some root ← IO.getEnv "VESPER_ARTIFACT_ROOT" | throw (IO.userError "missing artifact root")
  let some name ← IO.getEnv "VESPER_AUDIT_MODULE" | throw (IO.userError "missing module name")
  VesperModelAudit.checkAll (← IO.FS.realPath root) (← VesperProofAudit.parseName name)

#eval runModelAudit

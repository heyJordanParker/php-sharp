/- Writes `lean/Sharp/Lean/Imports.lean`, the lists the runner's import of the runtime library reads. It takes the
translator's source folder and the file to write, and runs on the built runtime library:

    lake build && lake env lean --run ../generate-imports.lean ../src Sharp/Lean/Imports.lean

It runs again when `lean-toolchain` or a file of `Sharp/Lean` changes, and CI compares what it writes then. -/
module

public import Lean
import all Lean.Environment

open Lean

/-- The modules of the runtime library a generated module or a check may name. -/
def roots : Array Name :=
  #[`Sharp.Lean.Law, `Sharp.Lean.String, `Sharp.Lean.Map, `Sharp.Lean.Interface, `Sharp.Lean.Proof]

def standardAxioms : Array Name := #[``propext, ``Classical.choice, ``Quot.sound]

def identifierStart (c : Char) : Bool := c.isAlpha || c == '_'

def identifierPart (c : Char) : Bool := c.isAlphanum || c == '_' || c == '\'' || c == '?' || c == '!' || c == '.'

/-- Each dotted name written in `text`, a string literal's content. -/
def identifiers (text : String) : Array String := Id.run do
  let mut found := #[]
  let mut word := ""
  for c in text.toList ++ [' '] do
    if (word.isEmpty && identifierStart c) || (!word.isEmpty && identifierPart c) then
      word := word.push c
    else if !word.isEmpty then
      found := found.push (if word.endsWith "." then (word.dropEnd 1).toString else word)
      word := ""
  return found

/-- The contents of the string literals of the Rust source `text`, its comment lines and its tests left out. -/
def literals (text : String) : Array String := Id.run do
  let code := (text.splitOn "#[cfg(test)]").head!
  let lines := (code.splitOn "\n").filter fun line => !line.trimAsciiStart.startsWith "//"
  let mut found := #[]
  let mut inside := false
  let mut escaped := false
  let mut literal := ""
  for c in ("\n".intercalate lines).toList do
    if escaped then
      escaped := false
      literal := literal.push c
    else if inside && c == '\\' then
      escaped := true
    else if c == '"' then
      if inside then
        found := found.push literal
        literal := ""
      inside := !inside
    else if inside then
      literal := literal.push c
  return found

/-- The names the translator's sources write, which hold every library function a generated module calls. -/
def written (source : System.FilePath) : IO (Array String) := do
  let translate := (← (source / "translate").readDir).map (·.path) |>.filter (·.extension == some "rs")
  let files := translate ++ #[source / "lean.rs", source / "library.rs", source / "package.rs"]
  let mut names := #[]
  for file in files do
    for literal in literals (← IO.FS.readFile file) do
      names := names ++ identifiers literal
  return names

/-- The import of `modules`, each with its proofs, at the level that reads statements alone. It reads the files the
runner reads of the modules `all`, proofs for `whole` and PHP#'s own alone, so Lean's own import decides what it holds of
each module as it does in the runner. -/
def imported (modules all : Array Name) (whole : NameSet) (compiled : Name → Bool) : IO ImportState := do
  let mut arts : NameMap ImportArtifacts := {}
  for module in all do
    let olean ← findOLean module
    let parts := if module.getRoot == `Sharp || whole.contains module then
        #[olean, olean.addExtension "server", olean.addExtension "private"] else #[olean]
    let ir := if module.getRoot == `Sharp || compiled module then
        #[olean.withExtension "ir.sig", olean.withExtension "ir"] else #[]
    arts := arts.insert module (.ofArrays #[← parts.filterM (·.pathExists), ← ir.filterM (·.pathExists)])
  let imports : Array Import := modules.map ({ module := ·, importAll := true })
  let (_, state) ← importModulesCore (globalLevel := .exported) imports arts |>.run
  return state

/-- `compiled` with every module the import of `modules` still misses when it reads compiled code of those alone: what
Lean holds of a module depends on the order its imports reach it, so the import runs until it misses none. -/
partial def complete (modules all : Array Name) (whole compiled : NameSet) : IO NameSet := do
  let imports : Array Import := modules.map ({ module := ·, importAll := true })
  try
    let state ← imported modules all whole compiled.contains
    let _ ← withImporting do
      finalizeImport state imports {} (leakEnv := true) (loadExts := false) (level := .exported) (isModule := false)
    return compiled
  catch error =>
    let message := toString error
    let [_, module] := message.splitOn "missing data file for module " | throw error
    if compiled.contains module.toName then throw error
    complete modules all whole (compiled.insert module.toName)

/-- The text of `name` inside a string literal. -/
def escaped (name : String) : String := (name.replace "\\" "\\\\").replace "\"" "\\\""

/-- One list as a `def` of the module written, each line on its own. The runner compares a name by its text. -/
def list (about name : String) (lines : Array String) : String :=
  let lines := (lines.qsort (· < ·)).toList.map escaped
  s!"\n/-- {about} -/\ndef {name} : String := \"\n{"\n".intercalate lines}\n\"\n"

public def main (args : List String) : IO Unit := do
  let [source, output] := args | throw <| IO.userError "usage: generate-imports.lean <translator source> <file>"
  initSearchPath (← findSysroot)
  let env ← importModules (roots.map ({ module := · })) {} (leakEnv := true) (loadExts := false)
  let exported ← withImporting do
    let imports : Array Import := roots.map ({ module := · })
    let (_, state) ← importModulesCore (globalLevel := .exported) imports {} |>.run
    finalizeImport state imports {} (leakEnv := true) (loadExts := false) (level := .exported) (isModule := false)

  -- The modules whose proofs are read: those holding a body, hidden without them, that a written function reaches.
  let mut pending : Array Name := #[]
  for name in ← written source do
    for candidate in [name.toName, `Sharp ++ name.toName] do
      if env.contains candidate then pending := pending.push candidate
  for (name, _) in env.constants.toList do
    if (`Sharp).isPrefixOf name then pending := pending.push name
  let mut seen : NameSet := {}
  let mut whole : NameSet := {}
  repeat
    let some name := pending.back? | break
    pending := pending.pop
    if seen.contains name then continue
    seen := seen.insert name
    let some (.defnInfo value) := env.find? name | continue
    unless (exported.find? name matches some (.defnInfo _)) do
      if let some index := env.getModuleIdxFor? name then
        whole := whole.insert env.header.moduleNames[index.toNat]!
    pending := pending ++ value.value.getUsedConstants
  -- A module read whole reads whole every module it imports with `import all`.
  let mut queue := whole.toList.toArray
  repeat
    let some module := queue.back? | break
    queue := queue.pop
    let some index := env.getModuleIdx? module | continue
    for next in env.header.moduleData[index.toNat]!.imports do
      if next.importAll && !whole.contains next.module then
        whole := whole.insert next.module
        queue := queue.push next.module
  -- The modules that hold no data, so the import reads their compiled code. One that holds none in an import of
  -- several roots holds none in an import of one of them.
  let mut everything : NameSet := {}
  let mut irAlone : NameSet := {}
  let checks := roots.map (#[·]) ++ #[roots]
  for check in checks do
    let state ← imported (check ++ whole.toList.toArray) env.header.moduleNames whole fun _ => true
    for module in state.moduleNames do
      everything := everything.insert module
      if let some held := state.moduleNameMap[module]? then
        unless held.hasData do irAlone := irAlone.insert module
  for check in checks do
    irAlone ← complete (check ++ whole.toList.toArray) env.header.moduleNames whole irAlone
  -- The names a proof is refused over: each that is an axiom outside the standard set, or rests on one.
  let mut rests : Std.HashMap Name Bool := {}
  for (first, _) in env.constants.toList do
    let mut stack : Array (Name × Bool) := #[(first, false)]
    repeat
      let some (name, expanded) := stack.back? | break
      stack := stack.pop
      let some info := env.find? name | continue
      let used := info.getUsedConstantsAsSet.toArray
      if expanded then
        let own := info matches .axiomInfo _ && !standardAxioms.contains name
        rests := rests.insert name (own || used.any fun c => rests.getD c false)
      else if !rests.contains name then
        rests := rests.insert name false
        stack := stack.push (name, true)
        for c in used do
          unless rests.contains c do stack := stack.push (c, false)
  let refused := rests.toList.toArray.filterMap fun (name, gap) => if gap then some name else none

  -- Each module's line: its name, then each of its files the import reads, which the runner and Mago's read ahead
  -- follow.
  let mut files : Array String := #[]
  for module in everything.toList do
    unless module.toString.toName == module do throw <| IO.userError s!"{module} does not read back from its text"
    let olean ← findOLean module
    let own := module.getRoot == `Sharp
    let mut read := #[("olean", olean)]
    if own || whole.contains module then
      read := read ++ #[("server", olean.addExtension "server"), ("private", olean.addExtension "private")]
    if own || irAlone.contains module then
      read := read ++ #[("ir.sig", olean.withExtension "ir.sig"), ("ir", olean.withExtension "ir")]
    let held ← read.filterM (·.2.pathExists)
    files := files.push s!"{module} {" ".intercalate (held.toList.map (·.1))}"
  let text := "/- Written by `generate-imports.lean`. Do not edit: run it again. -/\n\nnamespace Sharp.Runner.Imports\n"
    ++ list "Each module of the runtime library, with the files the import reads of it." "library" files
    ++ list "The names that are an axiom outside the standard set, or rest on one." "refused" (refused.map (·.toString))
    ++ "\nend Sharp.Runner.Imports\n"
  IO.FS.writeFile output text
  IO.println s!"library {everything.size}, whole {whole.size}, IR alone {irAlone.size}, refused {refused.size}"

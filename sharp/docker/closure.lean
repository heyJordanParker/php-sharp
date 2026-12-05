import Lean
open Lean

/-- Prints the path of each `.olean`, `.olean.private`, `.olean.server`, `.ir` and `.ir.sig` file of every module
`Init` and the named modules import, transitively, as their `.olean` files' import tables name them. -/
def main (modules : List String) : IO Unit := do
  let sysroot ← findSysroot
  initSearchPath sysroot
  let imports := ("Init" :: modules).toArray.map fun module => { module := module.toName : Import }
  let env ← importModules imports {} 0 (loadExts := false)
  let library := sysroot / "lib" / "lean"
  for module in env.header.moduleNames do
    for extension in ["olean", "olean.private", "olean.server", "ir", "ir.sig"] do
      let path := modToFilePath library module extension
      if ← path.pathExists then IO.println path

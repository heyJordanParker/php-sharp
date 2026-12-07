import Sharp.Lean.Steps

/-!
The tactic of `sharp_simp_all`, the `simp_all` the law checker's fixed steps run, whose syntax and simp sets
`Sharp/Lean/Steps.lean` builds in. It is a module of its own, as a built-in tactic's syntax kind exists only once the
plugin that declares it has run.
-/

namespace Sharp

open Lean Meta Elab Tactic

@[builtin_tactic Sharp.sharpSimpAll] def evalSharpSimpAll : Tactic := fun stx => withMainContext do withSimpDiagnostics do
  let { ctx, simprocs, .. } ← mkSimpContext stx (eraseLocal := true) (kind := .simpAll) (ignoreStarArg := true)
  let ctx := match ctx.simpTheorems.toList with
    | first :: rest => ctx.setSimpTheorems #[rest.foldl joinSimpTheorems first]
    | [] => ctx
  let simprocs := simprocs.filter (!·.simprocNames.isEmpty)
  let (result?, stats) ← simpAll (← getMainGoal) ctx (simprocs := simprocs)
  match result? with
  | none => replaceMainGoal []
  | some mvarId => replaceMainGoal [mvarId]
  return stats.diag

end Sharp

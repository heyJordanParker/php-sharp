import Lean.Meta.Tactic.Simp.RegisterCommand
import Lean.Elab.Tactic.Simp
import Lean.Meta.DiscrTree.Util

/-!
The simp sets the law checker's fixed steps rewrite with (spec section 28), one for the passes that keep an int step
folded and one for those that read it, and the syntax of `sharp_simp_all`, the `simp_all` they run in, which
`Sharp/Lean/SimpAll.lean` gives its tactic. `Sharp/Lean/Law.lean` tags each lemma with the set of each pass that
rewrites with it, so the library builds each set's index once, when it compiles, where a `simp_all only` that listed the
lemmas built each one's again on every call.

The sets and the syntax are built into the law checker, as Lean builds its `simp` and `seval` sets into itself
(`Lean/Meta/Tactic/Simp/Attr.lean`), so a generated module that imports `Sharp/Lean/Law.lean` names them without
importing the Lean modules that declare them: the checker's runner links this module and runs its initializers before it
imports anything, and the library compiles with this module's shared library as a plugin, which Lake's `plugins` setting
of `lakefile.toml` names.
-/

open Lean Meta Elab Parser Parser.Tactic

/-- The lemmas of the fixed steps' first pass: the monad's steps, a law's claim and the choices it makes, and the
facts a case holds, split into one fact for each branch and each value. An int step stays folded, so two steps that
compute from the same values stay one term. -/
builtin_initialize sharpStepExt : SimpExtension ← registerSimpAttr `sharp_step "the fixed steps' first pass"

/-- The lemmas of the fixed steps' second pass and of their last rewrite of a goal the passes leave open: those of
`sharp_step` and the ones that read an int step as the `Int` it gives. -/
builtin_initialize sharpFullExt : SimpExtension ← registerSimpAttr `sharp_full "the fixed steps' second pass"

namespace Sharp

/-- `into` with each lemma, definition to unfold and erased lemma of `other`. Each lemma keeps the keys its set built. -/
def joinSimpTheorems (into other : SimpTheorems) : SimpTheorems :=
  let add := fun (thms : SimpTheorems) (thm : SimpTheorem) => thms.addSimpTheorem thm
  let into := other.post.foldValues add (other.pre.foldValues add into)
  { into with
    toUnfold := other.toUnfold.fold (·.insert ·) into.toUnfold
    toUnfoldThms := other.toUnfoldThms.foldl (·.insert ·) into.toUnfoldThms
    erased := other.erased.fold (·.insert ·) into.erased }

/-- The `↓` or `↑` that says when a lemma rewrites: before entering a term's subterms or after. -/
private def simpDirection : Parser :=
  node `Lean.Parser.Tactic.simpPre "↓" <|> node `Lean.Parser.Tactic.simpPost "↑"

/-- The attribute of a simp set, as `Init/Tactics.lean` writes `simp`'s: `attribute [sharp_step ←]` reads a lemma
backward. -/
private def simpAttribute (set : String) : Parser :=
  symbol set >> optional simpDirection >> optional (unicodeSymbol " ←" " <-") >> optional (ppSpace >> priorityParser)

@[builtin_attr_parser] def sharp_step : Parser := leading_parser (simpAttribute "sharp_step")

@[builtin_attr_parser] def sharp_full : Parser := leading_parser (simpAttribute "sharp_full")

/-- The `discharger` clause of `simp_all`, as `Init/Tactics.lean` writes it. -/
private def dischargeClause : Parser := node `Lean.Parser.Tactic.discharger
  (atomic (" (" >> patternIgnore (nonReservedSymbol "discharger" <|> nonReservedSymbol "disch")) >> " := " >>
    withoutPosition Tactic.tacticSeq >> ")")

/-- An erasure `-thm` of `simp_all`'s lemma list. -/
private def simpEraseArgument : Parser := node `Lean.Parser.Tactic.simpErase ("-" >> termParser maxPrec)

/-- A lemma `↓thm`, `↑thm`, `← thm` or `thm` of `simp_all`'s lemma list. -/
private def simpLemmaArgument : Parser := node `Lean.Parser.Tactic.simpLemma
  (optional simpDirection >> optional (unicodeSymbol "← " "<- ") >> termParser)

/-- `simp_all` with one index: the definitions and lemmas the call names, with the lemmas of each set it names joined in,
and each hypothesis `simp_all` reads added to it. Simp tries the indexes of a call in order and takes the first that
rewrites a term, and `simp_all only` keeps its definitions and hypotheses in an index before every set, so with several
indexes each hypothesis is tried on a term before any lemma of a set. A simp set holds simprocs too, and simp reduces
each term it visits to look it up in each set's simprocs, so the call leaves out each set's simprocs that hold none.

The syntax is `simp_all`'s (`Init/Tactics.lean`), with the nodes of its arguments written out, as a built-in parser
can't name the syntax `Init` declares. -/
@[builtin_tactic_parser] def sharpSimpAll : Parser := leading_parser
  "sharp_simp_all" >> Term.optConfig >> optional dischargeClause >> optional (nonReservedSymbol " only") >>
    optional (" [" >> withoutPosition (sepBy (simpEraseArgument <|> simpLemmaArgument) "," ", " (allowTrailingSep := true)) >> "]")

end Sharp

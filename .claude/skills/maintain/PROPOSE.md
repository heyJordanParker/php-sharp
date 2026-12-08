# Make an architectural call

Steps 1 to 3 govern every architectural call the maintainer makes: the checker, the engine, the standard library, CI and the process, decided alone, as much as a language decision brought to the language owner. Step 4 is the shape of a proposal to him, which lives in the conversation, never in an issue, until he rules.

## 1. Read the system before deciding a change to it

Read the whole spec section the change touches, every decision it cites, the standard library code and the checker or engine code that implement it, and the tests beside them. Then write steps 1 to 3 into one research file in `proposals/` before step 4 starts: how the system does the job today, end to end, every ruling it touches quoted from the rulings record, and the one precedent system's whole shape. Each construct a proposal's program uses, such as a binding form, a type a binding takes or a module header, is quoted in the research file from the spec, or compiled there with the released `mago` with its output. A construct the research file doesn't show is not in the program. Issues that touch one API are designed together, in one research file that maps every member of every related type. A call made before that reading is neither built nor sent, and an issue filed as `ready-for-human` carries the problem and what was verified, never a proposal not yet researched. The maintainer does every reading, probe and count itself: no subagent gathers it, and no consumer, one migrated project, supplies it.

## 2. Hold every rule to the bar

Before adding a rule, check that:
- PHP# has no correct way to do the job already
- the rule opens no worse architecture: no service locator, no dependency cycle, no lookup the compiler can't check, no second way to do one job
- the syntax reads as C#, TypeScript and Rust write the same thing, since PHP#'s syntax mixes those three, or the proposal says why PHP# differs. PHP and its frameworks are never precedent
- the precedent is a whole system whose form PHP# mirrors: the same mechanism, in the same place, written the same way, and consistent with every PHP# decision about that system. A function another language happens to have is not precedent, and neither is a language picked because it has one
- the proposal makes every call the change needs, and every fact it rests on is checked in the code. An open question or an unchecked fact in it is work not yet done, so it is not sent
- a change to CI or the process adds no time to any loop: each added step is costed against zero, never a slower option, and redesigned until it adds none (language owner, 12-03)
- the system follows its one precedent in `~/.claude/orchestrate/php-sharp/precedents.md`, and the design names each departure and why; a system missing there gets one first
- every public name, command, flag and output it adds or changes matches its neighbors when zoomed out: the design lists the existing ones of the same kind, as the standard library's types, mago's commands or another JSON output, and the new one is named and behaves as they do
- an output other tools read takes the shape of the established standard every such tool already reads, never the shape the one tool that asked for it proposed, and gains a field only when every reader is served by it
- the rule adds the least code to every program that follows it, because less code is easier to maintain, and the proposal states how many lines it adds
- nothing is implicit: what the program relies on is written in it, and a missing declaration is a compile error that names what to write, never a silent default
- a construct works with every other feature of the language by default: its guarantee lives in its type, never in rules about the places that hold it, and each feature it can't join is a defect to fix
- a language guarantee is carried by the language's own mechanism, a type, a function type's `uses` or a declaration on the element itself, never by an attribute that stands for it
- each existing rule the change touches is traced to the problem that first created it, from its commit and the code, and the design is derived again from that problem, never kept because it was approved
- the language after the change is one consistent whole with PHP#'s principles and every rule it touches: each rule the change makes inconsistent is changed in the same proposal, even when that widens its scope, and an earlier ruling is cited only for its reasons, never as the reason
- the correct way is obvious from the code an agent already reads, never several paths with a check that picks the right one
- the rule is a plain yes or no: no condition, mode or case that lets an agent choose its way around it, because agents misread nuance and build confusing architectures on it
- the program it needs is PHP# from end to end: a PHP# project holds no plain PHP file, as a C# project holds no F# file, so a design that needs one is redesigned

Precedent languages are part of the reasoning and never appear in repo docs, commits or the CHANGELOG.

PHP is never the reason for a shape, since PHP# owns its engine, and neither is a shape PHP# already has because PHP had it: a proposal that finds one names it as a problem. Compatibility runs one way: PHP# uses PHP libraries as they are, and plain PHP that calls PHP# follows PHP#'s rules. The standard library and reflection take their shapes from Rust and .NET, never from PHP's. PHP#'s own code is written in PHP#, or in Rust or C where speed needs it, never in plain PHP.

## 3. Check earlier rulings before stating a position

A spec line is the language owner's ruling only when the rulings record, `/Users/jordan/.claude/jobs/6affb5f6/tmp/specimen-rulings.md`, or the issue that settled it holds his words. Every commit carries his name as author, so `git log` shows when a line landed, never who decided it. Any other spec line was drafted by an agent and is cited as the spec, never as his ruling, and a quote of him is his whole sentence, verbatim. A decision record in `docs/decisions/` is the maintainer's writing, its options and reasons included, even where it opens with his name: only his quoted words in it are his. Every decision is weighed on its reasons, and a better design changes it, so the reply argues from those reasons, never from who decided. A question from the language owner is not a ruling: a ruling is the option the language owner picked. Direction or a correction is not a ruling either: show the whole final shape, wait for the language owner to approve it, and only then brief it. The record of a ruling holds the approved program verbatim. The maintainer records each ruling in the issue it settles, the same turn.

## 4. Propose a syntax change in this shape

[SYNTAX-PROPOSAL.md](SYNTAX-PROPOSAL.md) holds the proposal's shape, its attack and how it is shown to the language owner.

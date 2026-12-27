# A build does the work of its edit: Frame

## Source

The language owner, 12-27, on a small compiler that builds 4,000 methods in 0.8 seconds:

> explore how we can use this library at php# and either
> a) use it directly to directly benefit us
> OR
> b) extrapolate some ideas and/or code that would benefit us

The answer took four ideas from it. His reply:

> nice, seems a little tame, tho?
> I want ambitious stuff. I want you to question our core architecture and core ideas. I want to get 100x faster than we are now. Rust is not the be all end all.
>
> Heck, we don’t even need to use rust. Focus on the results

What he said before on the same subject:

> THE GOAL IS RAW FUCKING SPEED. We want INSTANT compilation.
> Not by skipping shit. Not by cahcing shit. By being fucking fast.
> <cite>11-20</cite>

> BOTH of those are goddamn fuckign copign & hacking. I WANT RAW SPEED MOTHERFUCKER. STOP DODGING THE PROBLEM.
> <cite>11-25, on answers kept between runs, or a server that stays alive</cite>

> yes, this shoudl be incremental. if it's not it's abug.
> <cite>12-12, on a save that checks every file again</cite>

> it should all take less than .3 seconds for FULL coverage of any issue & instant feedback if the agent messed up something
> <cite>12-23</cite>

> our goal is rust memory usage; under 100MB for sure
> <cite>12-24, on a save of a large project</cite>

> 3s max
> <cite>12-24, on its first build</cite>

> I want to time everything in processor seconds, not clock seconds. In all proejcts.
> <cite>12-26</cite>

## Problem

An agent changes one method in a project of 5,853 files, and waits 1.1 to 2 seconds before it knows whether the change is right. Every agent does so after every edit, all day. In a fresh checkout it waits for a first build of 336 processor seconds, and so does every CI run.

A compiler written for this question lists the same files, and checks and compiles one edit, in 25 ms. It does the whole project in 0.3 seconds. So nearly all of the time goes to something other than the edit.

## Outcome

- A save answers with every error of the project, up to 100 times sooner than now.
- A first build with every law takes at most 3 seconds.
- Nothing an agent has today is lost: the same errors, every law proven, the same programs.

## Less about

- Asking today's questions less often. That is what the design of the save before this one does.

## More about

- What the compiler holds a project in, and how many times it walks a method.

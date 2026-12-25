# What it costs in time and load

```text title="Time and load, on a Mac under a load of 120"
a call in the page        5 ns with numbers, 0.4 µs with a short text, 1.5 µs with an object of two fields
a call on the server      75 µs there and back, so 13,000 a second for one program. Zod's own check takes 0.6 µs
a program starts          in 40 to 90 ms, with its startup calls
a Bun program             39 MB of memory with Zod. Its file is 89 MB on a Mac
React in a page           58 KB. Svelte 15 KB, Vue 33 KB, Solid 31 KB, each with one small component
packing four frameworks   6 s of processor time, types included. `sharp restore` does it, and a save repeats its own folder only
```

Each framework is packed by itself, so the plugins of two that both use `.tsx` never meet. On the server a request's first call takes an idle program, and another starts when none is idle.

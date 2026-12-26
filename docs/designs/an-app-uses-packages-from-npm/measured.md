# What it costs in time and load

```text title="Time and load, on a Mac under a load of 120"
a call in the page        5 ns with numbers, 0.4 µs with a short text, 1.5 µs with an object of two fields
React in a page           58 KB. Svelte 15 KB, Vue 33 KB, Solid 31 KB, each with one small component
packing four frameworks   6 s of processor time, types included. `sharp restore` does it, and a save repeats its own folder only
```

Each framework is packed by itself, so the plugins of two that both use `.tsx` never meet.

## Which package a page can use

`where-it-runs.mjs` packs 22 packages with esbuild, 0.16 s of processor time for each, once for each version. 20 pack for the browser.

## What a test that calls a package costs

One start of Playwright's headless Chrome 1200 on the Linux test host, with one page that loads date-fns and calls `addBusinessDays`, three runs each, in processor seconds (user plus system):

```text title="Processor seconds of Chrome and the page"
no call          0.10 to 0.17
1 call           0.11 to 0.12
100 calls        0.09 to 0.12
10,000 calls     0.07 to 0.09
```

The calls cost nothing that shows beside the start of Chrome, which a run with a page test pays once already.

# Whose way a page of a PHP# app uses a package

Shaped again from the language owner's words of 12-26: "why do we have TWO precedented systems", "How does Astro make the calls?" and "didn't we explicitly talk about NOT having server side javascript?"

## What Astro does

Astro's docs answer his question, and they don't fit this design:

- The code at the top of an Astro page runs on the server, so a package called there runs in JavaScript on the server.
- In the browser, a page calls a package from a `<script>` alone, never from the page's own code.
- A page can't pass a function to a component that runs in the browser. `onSelect=@this.pick` has no equal there.

So revision 18 named Astro for a use that Astro doesn't have. The types and the calls came from Swift's importer, as in revision 17, and the text no longer said so.

## Requirements

```text
R0  a page uses any package from npm, with every use checked             "broad support", "apply our checks & correctness"
R1  one system for the import, the calls and the tags                    "why do we have TWO precedented systems"
R2  no JavaScript on the server                                          "NOT having server side javascript"
R3  the page's own code calls a package and hands it a method            "what do those packages use?", his example's `onSelect`
R4  components of React, Svelte and Vue are tags                         "write in Svelte and React and use shadcn"
R5  PHP# holds no code for one framework                                 "custom adapters & shit per framework"
R6  one way, and each mistake shows at the earliest point                "the ONLY way", "shift left"
```

Out: a list of the servers that a package may reach. Nobody asked for one, and it broke Stripe's card field.

## Shapes

```text
                                                     R0   R1   R2   R3   R4   R5   R6
A  Astro for the tags, Swift for the calls            yes  no   yes  yes  yes  yes  yes   revisions 17 and 18
B  Astro whole                                        no   yes  no   no   yes  yes  no
C  Kotlin's npm(...) and its written declarations     yes  yes  yes  yes  no   no   yes   React alone, by a wrapper library
D  SvelteKit whole                                    yes  yes  yes  yes  yes  yes  yes   chosen
```

- **D is what the pages copy already.** `a-page-runs-php-sharp-in-the-browser` copies SvelteKit, and he called it "excellent as precedent here, I like it". A package is one more thing a page imports.
- **How D makes a call:** the page's script has `import tippy from 'tippy.js'`, and calls `tippy(element, { content })`. A component is a tag, and a function is an attribute as any other value is. `{@attach}` hands an element to a package. TypeScript checks each use against the package's types. All of it stands in Svelte's docs.
- **R2 in D:** SvelteKit runs a page's script on the server first, and its docs give three ways to keep a package in the browser. PHP# has one: a package always is.
- **Which pages run in the browser:** he asked "how do we know & differentiate frontend from backend shit?" The pages design answers with one line at the top of a page. A tag or a call of a package now calls for that line, as `@onclick` does.
- **A test of a function that uses a package:** a new SvelteKit project has Vitest, whose browser tests run in a real browser. `sharp test` already runs a headless Chrome for pages, so such a test runs there. Running it in Bun was the other way, and would need a second JavaScript engine that behaves unlike the visitor's.
- **R4 and R5 in D:** Svelte draws a React component through a package made for that, `svelte-preprocess-react`. PHP# takes such a package from Astro's integrations, because one shape covers React, Svelte, Vue and Solid. It is a dependency the app lists, as Vite is a tool the build runs.

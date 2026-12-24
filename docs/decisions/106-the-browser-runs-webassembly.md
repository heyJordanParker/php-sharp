# 106. The browser runs PHP# as WebAssembly, in a framework of PHP#'s own

A developer writes a full stack app in PHP#, so the code in the browser needs a form to run in, and its pages need a framework.

## Decision

PHP# compiles to WebAssembly for the browser, with the compiler that writes the native build. The framework is PHP#'s own and part of the language. It is modelled on SvelteKit, with PHP#'s routing and folders. Packages from npm are a separate part: PHP# code uses one as it is, whether it draws something, as a React component does, or only holds functions, as Zod and date-fns do. PHP# never rebuilds one. Support is broad before it is perfect, so a package that PHP# can't check fully still works. A React, Svelte or Vue component is drawn in the browser only, never on the server, so the server runs JavaScript only for a package that server code calls.

## Options

### Chosen: WebAssembly

One compiler writes the server and the browser part, and an `int` is exact to 64 bits in both. 97% of visitors have a browser that runs it.

### Rejected: JavaScript

It needs a second compiler, and its numbers are exact only to 53 bits, so a price rule could give two answers.

### Rejected: React or Svelte as the way to write a page

An agent would have three ways to write one button, and PHP# can check nothing inside two of them.

## Precedent

- **Chosen:** SvelteKit. A compiler works out at build time which part of the page each value changes. Two deviations: it writes WebAssembly, and the routing and folders are PHP#'s.

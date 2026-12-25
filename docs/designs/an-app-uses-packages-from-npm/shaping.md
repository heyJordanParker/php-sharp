# Which servers a page with a package may reach

After the language owner's words on revision 13: "shift left & cover the high level too; also I want a high quality state diagram", and "if our core plan is to use web assembly, what do those packages use?"

## Requirements

```text
R0  a page with a package from npm works on its first visit
R1  each mistake shows at the earliest of add, build, test and run       "shift left"
R2  the right way is the only way, and no step asks for a guess          "make the CORRECT way to do shit the ONLY way"
R3  a package works as its author wrote it                               "I import the BEST package available", "broad support"
R4  no code of a package runs on the developer's machine before the app or a test calls it
R5  the whole is shown first, with its states                            "cover the high level too", "state diagram"
R6  it says what a package runs as beside WebAssembly                    "what do those packages use?"
```

Revisions 13 to 15 also held that a bad package can't send data to a server nobody listed. That was ours: nobody asked for it, and no app here has met it.

## Shapes

```text
                                                        R0  R1  R2  R3  R4
A  a list, and the page shows what is missing            no  no  yes no  yes   revision 13
B  a list on each package's line, asked for by the build  no  yes no  no  yes   revision 14
C  a list, and a test that opens the page fails           no  no  yes no  yes   revision 15
D  no list: a page loads what its packages load           yes yes yes yes yes   chosen
```

- **A list breaks packages that load their vendor's script.** Stripe's names js.stripe.com alone. The script from there calls api.stripe.com and hooks.stripe.com. A test may not run that script, so a buyer is the first to meet the refusal.
- **D has no missing server to find.** The build still finds a wrong name, value, type or place, and a test a wrong answer.
- **R2 needs one error of its own in D:** a package loaded from a CDN by a script tag, with glue nobody checks. The list refused it before. Its address names the package, so the build refuses that address and says what to run. A library that its author serves alone, as code.jquery.com does, isn't known by its address and still loads.

An app that wants such a limit sets the `Content-Security-Policy` header itself, as with any other page.

R5 and R6 are met by `## Architecture` of the design in every shape.

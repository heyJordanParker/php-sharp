# How a missing server is found before a visitor finds it

After the language owner's words on revision 13: "shift left & cover the high level too; also I want a high quality state diagram", and "if our core plan is to use web assembly, what do those packages use?"

## Requirements

```text
R0  a page with a package from npm works on its first visit, and a mistake stops earlier than that
R1  each mistake shows at the earliest of add, build, test and run       "shift left"
R2  the right way is the only way, and no step asks for a guess          "make the CORRECT way to do shit the ONLY way"
R3  a bad version of a package can't send data to a server nobody listed  the list he was shown in revision 13
R4  one list, in one place                                               "ONE correct way"
R5  no code of a package runs on the developer's machine before the app or a test calls it
R6  the whole is shown first, with its states                            "cover the high level too", "state diagram"
R7  it says what a package runs as beside WebAssembly                    "what do those packages use?"
```

Boundary: no limit for one package alone. All packages of a page share its JavaScript, and a browser's policy holds for the page.

## Shapes

```text
                                                        R0 R1 R2 R3 R4 R5
A  the list, and the page shows what is missing          no no yes yes yes yes   revision 13
B  a list on each package's line, asked for by the build yes yes no no  no  yes   revision 14
C  the build runs each package and watches its requests  yes yes yes yes yes no
D  the list, and a test that opens the page fails        yes yes yes yes yes yes  chosen
```

- **B fails R2:** of 22 packages, 14 name a server or don't pack for a page, and most names are links or file formats. Nobody can tell which are called. It fails R3, because the limit would be the page's and not the package's.
- **D rests on two things that exist in designs:** a test opens the app's page in Chrome, in `tests-that-click/design.md`, and nothing real is reached from a test.
- **What D leaves:** a page no test opens. There the browser refuses the server, and `sharp run` and the app's log name it.

R6 and R7 are met by `## Architecture` of the design in every shape.

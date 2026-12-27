# How the compiler of the design is checked

1. **The same errors:** every test of today's checker runs on the new rules, and each planted mistake of `spike-checker.md` gives the same line and code from both, until the old checker is gone.
2. **A save equals a first build:** 12 edits of a generated project of 60 classes, such as a body, a signature, a parent, a moved line and a deleted class. After each, the errors and rows equal a first build's.
3. **Only what the edit reaches:** a moved line walks no body, by the build's own count.
4. **A stopped build, a damaged file and two builds at once** end with a first build's rows.
5. **The same program:** each program of the native tests prints the same from the generator, LLVM and the interpreter.
6. **The compiler compiles itself:** the rules built by the last release and by the new one are the same bytes.
7. **No edit is missed on a Mac:** 10,000 edits of a project of 5,853 files on a loaded Mac, each with a build after it. Every build sees its edit.

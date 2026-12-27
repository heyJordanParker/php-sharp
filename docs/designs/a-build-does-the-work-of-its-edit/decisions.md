# The decisions this design adds

`docs/decisions/112`, "The compiler holds a program as numbered rows":

> Every name, type, declaration and answer is one row of fixed size, and rows name each other by number. The file on disk is what the compiler reads in memory. Objects compared by content cost 80 times as much for each method. It replaces the store that decisions 104 and 105 were written for, and keeps what both say: an answer holds no position, and belongs to one part of a declaration.

`docs/decisions/113`, "The rules of PHP# are written in PHP#":

> A rule about the language is PHP# code over the rows, on the API a project's own check has. Rust keeps what works on raw memory, which PHP# can't touch: the mapped file, the generator's machine code, and the calls to Z3 and LLVM. The rules had to be written again to read rows, and in Rust they would be written once more later. A walk in PHP# takes about twice the processor time of C++, and is still about 40 times cheaper than the old rules in Rust.

`docs/decisions/114`, "Only a published program is optimized":

> `sharp run` and `sharp test` write machine code in one pass, and `sharp publish` uses LLVM. An agent runs a build once or twice, and a user runs a published program for months.

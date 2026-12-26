# What the prototype of the save measured

A prototype of this store ran 141 edits spread over the frozen project. It asks single methods, once. The project's check doesn't load there, so the last column adds the 12 MB of a small one, which also takes 0.03 s and 0.3 billion. Load 4 to 11 on 20 cores, 8 threads.

| Edits, median / nine in ten under | Seconds | Billion instructions | MB | MB with a check |
| --- | --- | --- | --- | --- |
| 50 inside a method | 0.11 / 0.13 | 1.1 / 1.2 | 46 / 52 | 58 / 64 |
| 91 of a signature | 0.11 / 0.14 | 1.1 / 1.4 | 47 / 58 | 59 / 70 |

Two of the 141 missed, one at 0.30 s and one at 108 MB.

**The widest edit,** all at once, without writing its answers and without the project's own checks:

| What it asks | Processor seconds | Billion instructions | MB |
| --- | --- | --- | --- |
| whole classes | 1.11 | 5.36 | 129 |
| the attribute, with only the changed names loaded | 0.73 | 2.99 | 101 |
| the attribute, with all it loaded before | 0.83 | 3.28 | 125 |

Each took more than 0.22 s. The right errors need a load between the last two rows.

Asked in groups of 100 files, each letting its declarations go, whole classes took 102 MB where all at once took 133.

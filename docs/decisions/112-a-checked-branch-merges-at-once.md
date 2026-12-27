# 112. A checked branch merges at once

A builder's branch passes every check once and then merges into whatever `master` is, modelled on Google's trunk. `master`'s own run checks the sum, and only a sum that passed is released.

Rejected: a run on the exact commit `master` will hold. Each push then undoes every other run, and builders wait in line.

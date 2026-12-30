# What each of the 40 forms gets

Prototype 24e734a592a, Mac test host, each form a one-law project. `unlimited` means no step limit; `built` means the limits of the build.

**Proven, 19:** `d-divides`, `d-floor`, `d-remainder`, `n-commute`, `n-even`, `n-expand`, `n-grows`, `n-square`, `q-count-keys`, `q-kv`, `q-merge-count`, `q-merge-has`, `q-merge-more`, `q-set-count`, `q-set-twice`, `s-filter-count`, `s-join`, `s-map-count`, `s-text`.

**Refused with a value, 7 of the 12 broken, 6 of them at the count (`n-triple` ends open there):** `n-false` (`a = 1, b = 1`), `n-triple` (`a = 12, b = 9, c = 15`), `q-merge-false` (`a = ["": -9223372036854773371], b = ["": 0]`), `r-even` (`n = 1`), `r-nonsense` and `r-odd` (`n = -9223372036854775805`), and `r-three`, three laws with those values.

**Refused with no value, 5 of the 12 broken:** `r-count`, `r-fact`, `r-sum`, `r-sum-pos`, `r-true-even`. Z3 finds a value, the run of the code does not break the law on it, so the error prints as an unproven law, "no value of it is confirmed".

**Nine without a proof or a value:**
- `n-cubes`: never ends unlimited. With no limit it did not end in 270 seconds. At the count of 1,466,000 steps it ends unproven in at most about 3 processor seconds, as the UX section shows. Why: products of unknowns can't always end.
- `s-filter-twice`: true. Z3 answers "incomplete array theory" after 63,952,031 steps, 12.0 seconds unlimited. At the count it ends unproven. Why: Z3 reports its array theory incomplete on it. Taking out the lazy build of library definitions brings it to 15,771,248 steps and costs 0.2 processor seconds on the whole project.
- Seven the checker refuses before Z3, each correctly:
  - `q-set-get`: a `Map` read by a bare index, whose key may be missing
  - `q-sized`: `toList` on a `Map`, which `sharp` does not model
  - `r-collatz`, `r-fib`, `r-gcd`, `r-gcd-divides`: recursion that does not get smaller
  - `s-map-sum`: `sum` does not exist on a `List`

**Measured with reals first, and refused:** asking the reals first proves 830 laws as well, but it changes the meaning of `/`, so `d-floor`, `(a / b) * b <= a`, was proven over real division, a different claim. Rev17's single integer ask proves it in 1,498 steps, so the 830 count stands for it.

# What a native program counts

The Precedent is Swift: whoever calls a method keeps its arguments alive until it returns, so the method doesn't count them.

## In all code

- **A parameter, and `this`:** not counted, unless the method assigns to the parameter.
- **What is kept:** counted, in a field, a collection, a result or a closure.
- **A value read from an object and passed on:** counted by the caller for the length of the call, because the method may change the field it came from.
- **A text written in the code:** never freed. It goes uncounted where that needs no check in every count.

## In the copy that `parallel()` runs

Its counts are atomic, and cores that write one count take turns. In one measured program, that made a loop reading a shared object five times slower than on PHP's engine.

- **The elements, the captured values, and what is read from them at any depth:** not counted while the function only reads them. They live as long as the run, and nothing in them can change, because the build refuses such a write as `parallel-shared-write`.
- **What the function makes itself:** counted as in all code, since it may change that.

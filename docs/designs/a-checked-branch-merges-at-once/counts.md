# What our own runs say

Counted from the last 400 land runs, 12-20 to 12-26.

## Two changes that pass alone and break together

Ten times, a change passed on one `master` and ran whole again on a newer one. It passed each time. That count is too small for a rate, so the red-master issue covers it.

## Two changes to the same lines

Of the last 110 lands, 9% conflict with one other thread's land, and 21% with two.

## The Mac

I replayed the changes as they were sent, every failed one included, with one Mac that takes them in order. `master`'s runs take their place among them. The Mac's job took 14 to 20 minutes on 12-26, and the replay uses 15.

**12-20 to 12-23, 197 changes.** The Mac is busy 71 of 96 hours.

- Half of the lands reach `master` within 44 minutes of being sent.
- Nine in ten do within 85, and the slowest within 141.
- The sum is checked a median of 30 minutes after a merge.

**12-24 to 12-26, 127 changes.** The Mac is busy 49 of 72 hours.

- The same three are 25, 40 and 57 minutes.
- The sum is checked a median of 20 minutes after a merge.

What really happened was 20, 63 and 498 minutes on the first four days, and 20, 59 and 463 on the last three. That count starts when a builder sends, so it leaves out the hours a builder waits before it may.

With a Mac job of 10 minutes, the replay gives 17, 34 and 52 on the first four days. Making that job shorter is a task of its own.

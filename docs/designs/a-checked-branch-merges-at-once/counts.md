# What our own runs say

Counted from the last 400 land runs, 12-20 to 12-26.

## Two changes that pass alone and break together

Ten times, a change passed on one `master` and ran whole again on a newer one. It passed each time. That count is too small for a rate, so the red-master issue covers it.

## Two changes to the same lines

Of the last 110 lands, 9% conflict with one other thread's land, and 21% with two.

## The Mac

I replayed the changes as they were sent, every failed one included, with one Mac that takes them in order. `master`'s runs take their place among them. The Mac's job took 14 to 20 minutes on 12-26, and the replay uses 15.

A merge made while a land runs refuses that land in 11 of 100 cases, which gives the 21% above for two. That land is sent again 10 minutes later, with a whole new run. The numbers are the mean of 200 replays.

**12-20 to 12-23, 197 changes.** The Mac is busy 73 of 96 hours.

- Half of the lands reach `master` within 54 minutes of being sent, and nine in ten within 128.
- The slowest takes 325. Without conflicts it takes 141.
- 15 second runs for 112 lands.
- The sum is checked a median of 35 minutes after a merge.

**12-24 to 12-26, 127 changes.** The Mac is busy 50 of 72 hours.

- The same three are 26, 43 and 85 minutes.
- 2 second runs for 71 lands.
- The sum is checked a median of 21 minutes after a merge.

What really happened was 20, 63 and 498 minutes on the first four days, and 20, 59 and 463 on the last three. That count starts when a builder sends, so it leaves out the hours a builder waits before it may.

With a Mac job of 10 minutes, the replay gives 17, 39 and 91 on the first four days. Making that job shorter is a task of its own.

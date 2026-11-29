# Speed experiments

Every speed experiment, kept or dropped, is one file in this folder holding one line, so none is tried twice. Each count is one `benchmark/speed.php` counts, or a CI job's measured time. Before a speed change is designed, this folder is searched for the same change, and one that repeats a dropped line needs a new reason.

Each file is named `<MM-DD>-<issue>-<slug>.md`: the date the line gives, the issue it names (`none` when it names none), and three to five lowercase words of its change joined by `-`. A second file that would get the same name ends in `-2`. One file per experiment means two pull requests that each log one never change the same file.

`- MM-DD <target>: <change> (<issue>, <sha>): <count before> -> <count after>; kept | dropped: <why>`

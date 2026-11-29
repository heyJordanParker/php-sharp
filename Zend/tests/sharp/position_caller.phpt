--TEST--
A Position.current() default gives each direct PHP# call its own position, and a call through a function value or plain PHP the position of the parameter's declaration
--FILE--
<?php
require __DIR__ . '/vendor/autoload.php';
// Prints each position the Callers fixture's calls give, as `file line:column function`, then the ones a plain PHP
// caller gets, which are the positions of the parameters' declarations.
function print_positions(iterable $positions): void
{
    foreach ($positions as $position) {
        echo basename($position->file), ' ', $position->line, ':', $position->column, ' ', $position->function, "\n";
    }
}

print_positions(Callers\Desk::calls());
echo "== a plain PHP caller\n";
print_positions([Callers\Reports::logSlow('plain PHP'), (new Callers\Reports())->seen(1), (new Callers\Note())->made]);
?>
--EXPECT--
Desk.sharp 12:13 Callers.Desk.calls
Given.sharp 1:1 Callers.given
Desk.sharp 14:13 Callers.Desk.calls
Desk.sharp 15:13 Callers.Desk.calls
Reports.sharp 5:70 Callers.Reports.logSlow
Desk.sharp 17:13 Callers.Desk.calls
Note.sharp 14:27 Callers.Note.blank
Copy.sharp 5:21 Callers.Copy.Copy
Desk.sharp 20:13 Callers.Desk.calls
Desk.sharp 21:13 Callers.Desk.calls
Desk.sharp 22:13 Callers.Desk.calls
Desk.sharp 23:13 Callers.Desk.calls
Desk.sharp 24:13 Callers.Desk.calls
== a plain PHP caller
Reports.sharp 5:70 Callers.Reports.logSlow
Reports.sharp 7:54 Callers.Reports.seen
Note.sharp 7:33 Callers.Note.Note

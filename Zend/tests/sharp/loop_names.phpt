--TEST--
`break name` and `continue name` leave or continue the PHP# loop of that name from a loop inside it, from `for`, `for`-`of`, `while` and `do` loops, and a plain `break` leaves the innermost loop
--FILE--
<?php
require __DIR__ . '/vendor/autoload.php';
use LoopNames\Walks;

echo 'from for-of: ', json_encode(Walks::orders([[1, 2], [3, 0, 4], [5, -1, 6], [7, 99, 8], [9]], 50)), "\n";
echo 'from for: ', json_encode(Walks::counters(5)), "\n";
echo 'from while: ', json_encode(Walks::whiles(5)), "\n";
echo 'from do: ', json_encode(Walks::dos(5)), "\n";
echo 'to a for whose counter each pass keeps: ', json_encode(Walks::fresh(5)), "\n";
?>
--EXPECT--
from for-of: ["1","2","|","3","5","|","7"]
from for: ["0.1","0.2","|","1.1","2.1","2.2","|","3.1"]
from while: ["1.1","1.2","1.3","|","2.1","3.1","3.2","3.3","|","4.1"]
from do: ["1.1","1.2","1.3","|","2.1","3.1","3.2","3.3","|","4.1"]
to a for whose counter each pass keeps: [0,1,2,3]

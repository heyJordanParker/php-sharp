<?php

// Writes the word count's input to the file argv[1] names: 200,000 lines of 12 words, 2.4M words drawn from a
// vocabulary of 5,000, the first words far more often than the last. mt_rand with a fixed seed gives the same bytes on
// every run and every PHP since 7.1, so every run of benchmark/cli.sh counts the same words.
mt_srand(2718);
$letters = 'abcdefghijklmnopqrstuvwxyz';
$vocabulary = [];
for ($index = 0; $index < 5000; $index++) {
    $word = '';
    for ($length = mt_rand(3, 9); $length > 0; $length--) {
        $word .= $letters[mt_rand(0, 25)];
    }
    $vocabulary[] = $word;
}
$out = fopen($argv[1], 'w');
for ($line = 0; $line < 200000; $line++) {
    $words = [];
    for ($index = 0; $index < 12; $index++) {
        $draw = mt_rand() / mt_getrandmax();
        $words[] = $vocabulary[(int) (4999 * $draw * $draw * $draw)];
    }
    fwrite($out, implode(' ', $words) . "\n");
}
fclose($out);

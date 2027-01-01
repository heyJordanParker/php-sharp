<?php
// Statements in the shape one pass of the native compiler looks for, with what makes the pass wrong if it looks away:
// another holder of the value, a throw half way, a text with characters of more than one byte, an object twice in a list.

declare(strict_types=1);

namespace Fuzz;

use Random\Randomizer;

final class Idioms
{
    private const ALL = [
        'extend', 'extendEntry', 'take', 'takeField', 'exchange', 'spent', 'chain', 'parts', 'views', 'splice', 'letters',
        'branches', 'choices', 'walked', 'aliases', 'borrowed', 'constants', 'changesWhileRead', 'cuts', 'grid', 'sets',
        'nodes', 'cells', 'yields', 'escapes', 'held', 'counted', 'keyed', 'narrowed', 'finals', 'statics', 'mapped',
        'labels', 'captured', 'sorts', 'exact', 'records', 'waits', 'reentrant', 'divided', 'ordered', 'picked', 'compound', 'nullsafe', 'matches', 'once', 'parsed',
    ];

    /**
     * The shapes that the programs of one group use, since one use of a value anywhere can turn a pass off for all.
     *
     * @return list<string>
     */
    public static function chosen(int $group): array
    {
        $random = new Randomizer(new \Random\Engine\Xoshiro256StarStar($group));
        $keys = $random->pickArrayKeys(self::ALL, $random->getInt(3, 14));

        return array_map(static fn (int $key): string => self::ALL[$key], $keys);
    }

    /**
     * @param list<string> $chosen
     * @return list<St>|null
     */
    public static function write(Generator $g, Randomizer $random, array $chosen): ?array
    {
        $name = $chosen[$random->getInt(0, count($chosen) - 1)];

        $statements = self::$name($g, $random);
        if ($statements !== null) {
            $g->closes(implode("\n", array_map(static fn (St $statement): string => $statement->sharp(''), $statements)));
        }

        return $statements;
    }

    private static function st(array $sharp, array $php): St { return new St($sharp, $php); }

    /** @return list<St> */
    private static function with(array $statements, ?St ...$shown): array
    {
        return array_values(array_filter([...$statements, ...$shown]));
    }

    // extend.rs: `list = [...list, item]` adds in place, where no other holder reads the list.
    private static function extend(Generator $g, Randomizer $random): array
    {
        [$list, $other, $i] = [$g->fresh(), $g->fresh(), $g->fresh()];
        $start = $g->of('List<int>', 1);
        $g->keep($i, 'int', false);
        $g->keep($list, 'List<int>');
        $item = $g->of('int', 2);
        $keeps = $random->getInt(0, 2);
        $sharp = ["List<int> $list = ", $start, ";\nList<int> $other = [];\nfor (let $i = 0; $i < 4; $i++) {\n"];
        $php = ["\$$list = ", $start, "; \$$other = []; for (\$$i = 0; \$$i < 4; \$$i++) {"];
        if ($keeps === 0) {
            $sharp[] = "    if ($i == 2) { $other = $list; }\n";
            $php[] = "if (\$$i === 2) { \$$other = \$$list; }";
        }
        array_push($sharp, "    $list = [...$list, ", $item, $keeps === 1 ? ", $list.count()];\n}" : "];\n}");
        array_push($php, "\$$list = [...\$$list, ", $item, $keeps === 1 ? ", count(\$$list)]; }" : ']; }');
        $g->forget($i);
        $g->keep($other, 'List<int>');

        return self::with([new St($sharp, self::fixed($php, $i))], $g->shows($list, 'List<int>'), $g->shows($other, 'List<int>'));
    }

    /** The loop's counter is read after the loop in no program, so PHP gives it a value there. */
    private static function fixed(array $php, string $counter): array
    {
        $php[] = " \$$counter = 0;";
        array_unshift($php, "unset(\$$counter); ");

        return $php;
    }

    private static function extendEntry(Generator $g, Randomizer $random): array
    {
        [$map, $before, $key, $of] = [$g->fresh(), $g->fresh(), $g->fresh(), $g->fresh()];
        $keys = $g->of('List<string>', 1);
        $start = $g->of('Map<string, List<int>>', 0);
        $g->keep($key, 'string', false);
        $item = $g->of('int', 2);
        $early = $random->getInt(0, 1) === 1;
        $st = self::st(
            ["Map<string, List<int>> $map = ", $start, ";\nconst $before = $map;\nfor (const $of of ", $keys, ") {\n    const $key = Hide.word($of, 0);\n    $map" . "[$key] = [...($map" . "[$key] ?? []), ", $item, "];\n}"],
            ["\$$map = ", $start, "; \$$before = \$$map; foreach (", $keys, " as \$$key) { set(\$$map, \$$key, [...(get(\$$map, \$$key) ?? []), ", $item, "]); } \$$key = '';"],
        );
        $g->forget($key);
        $g->keep($map, 'Map<string, List<int>>');
        $g->keep($before, 'Map<string, List<int>>', false);

        return self::with([$st], $g->shows($map, 'Map<string, List<int>>'), $early ? $g->shows($before, 'Map<string, List<int>>') : null);
    }

    // take.rs: the read of an entry takes its list, since the code writes it back.
    private static function take(Generator $g, Randomizer $random): array
    {
        [$map, $held, $alias] = [$g->fresh(), $g->fresh(), $g->fresh()];
        $start = $g->of('Map<string, List<int>>', 0);
        [$name, $nameAgain] = [$g->fresh(), $g->fresh()];
        $of = $g->hidden($g->of('string', 1));
        $head = self::st(["const $name = ", $of, ';'], ["\$$name = ", $of, ';']);
        $key = new Ex('string', 20, [$name], ["\$$name"]);
        $keyAgain = $key;
        if ($random->getInt(0, 1) === 1) {
            $of = $g->hidden($g->of('string', 1));
            $head = self::st([...$head->sharp, "\nconst $nameAgain = ", $of, ';'], [...$head->php, " \$$nameAgain = ", $of, ';']);
            $keyAgain = new Ex('string', 20, [$nameAgain], ["\$$nameAgain"]);
        }
        $item = $g->of('int', 2);
        $kind = $random->getInt(0, 3);
        $write = [["$held.add(", ');'], ["\$$held" . '[] = ', ';']];
        $sharp = ["Map<string, List<int>> $map = ", $start, ";\n"];
        $php = ["\$$map = ", $start, '; '];
        if ($kind === 1) {
            $sharp[] = "const $alias = $map;\n";
            $php[] = "\$$alias = \$$map; ";
        }
        array_push($sharp, "let $held = $map" . '[', $key, "] ?? [];\n");
        array_push($php, "\$$held = get(\$$map, ", $key, ') ?? []; ');
        if ($kind === 2) {
            $sharp[] = "const $alias = $map;\n";
            $php[] = "\$$alias = \$$map; ";
        }
        array_push($sharp, $write[0][0], $item, $write[0][1] . "\n$map" . '[', $keyAgain, "] = $held;");
        array_push($php, $write[1][0], $item, $write[1][1] . " set(\$$map, ", $keyAgain, ", \$$held);");
        $g->keep($map, 'Map<string, List<int>>');
        $g->keep($held, 'List<int>');
        $shown = null;
        if ($kind === 1 || $kind === 2) {
            $g->keep($alias, 'Map<string, List<int>>', false);
            $shown = $g->shows($alias, 'Map<string, List<int>>');
        }

        return self::with([$head, new St($sharp, $php)], $g->shows($map, 'Map<string, List<int>>'), $shown);
    }

    private static function takeField(Generator $g, Randomizer $random): ?array
    {
        $node = $g->pick('Node');
        if ($node === null) {
            return null;
        }
        [$held, $other] = [$g->fresh(), $g->fresh()];
        $item = $g->of('int', 2);
        $middle = $random->getInt(0, 2);
        $sharp = ["let $held = $node.items;\n" . ($middle === 1 ? "const $other = $node.items;\n" : '') . "$held.add(", $item, ");\n$node.items = $held;"];
        $php = ["\$$held = \${$node}->items; " . ($middle === 1 ? "\$$other = \${$node}->items; " : '') . "\$$held" . '[] = ', $item, "; \${$node}->items = \$$held;"];
        $g->keep($held, 'List<int>');
        if ($middle === 1) {
            $g->keep($other, 'List<int>', false);
        }

        return self::with([new St($sharp, $php)], $g->shows($node, 'Node'), $middle === 1 ? $g->shows($other, 'List<int>') : null);
    }

    // exchange.rs: two elements change places and nothing is counted.
    private static function exchange(Generator $g, Randomizer $random): ?array
    {
        $type = ['int', 'string', 'Point', 'Node', 'Shape'][$random->getInt(0, 4)];
        $list = $g->pick("List<$type>", true);
        if ($list === null) {
            return null;
        }
        [$one, $i, $j] = [$g->fresh(), $g->fresh(), $g->fresh()];
        [$a, $b] = [$g->of('int', 1), $g->of('int', 1)];
        $before = $g->fresh();
        $shares = $random->getInt(0, 1) === 1;
        $st = self::st(
            ["const $i = ", $a, ";\nconst $j = ", $b, ";\n" . ($shares ? "const $before = $list;\n" : '') . "const $one = $list" . "[$i];\n$list" . "[$i] = $list" . "[$j];\n$list" . "[$j] = $one;"],
            ["\$$i = ", $a, "; \$$j = ", $b, ';' . ($shares ? " \$$before = \$$list;" : '') . " \$$one = at(\$$list, \$$i); put(\$$list, \$$i, at(\$$list, \$$j)); put(\$$list, \$$j, \$$one);"],
        );
        $g->keep($one, $type, false);
        if ($shares) {
            $g->keep($before, "List<$type>", false);
        }

        return self::with([$st], $g->shows($list, "List<$type>"), $shares ? $g->shows($before, "List<$type>") : null);
    }

    // spent.rs: a loop takes each element out of a list nothing reads after it.
    private static function spent(Generator $g, Randomizer $random): array
    {
        $type = ['string', 'Point', 'Node', 'Shape'][$random->getInt(0, 3)];
        [$list, $item, $kept] = [$g->fresh(), $g->fresh(), $g->fresh()];
        $values = $g->of("List<$type>", 1);
        $twice = $random->getInt(0, 2);
        $sharp = ["const $list = ", $values, ";\nList<$type> $kept = [];\nfor (const $item of $list) {\n    $kept.add($item);\n}"];
        $php = ["\$$list = ", $values, "; \$$kept = []; foreach (\$$list as \$$item) { \$$kept" . "[] = \$$item; }"];
        if ($twice === 1) {
            $sharp[] = "\nfor (const $item of $list) {\n    $kept.insert(0, $item);\n}";
            $php[] = " foreach (\$$list as \$$item) { insert(\$$kept, 0, \$$item); }";
        }
        $g->keep($kept, "List<$type>");

        return self::with([new St($sharp, $php)], $g->shows($kept, "List<$type>"));
    }

    // fuse.rs: a chain of calls is one loop, and a throw in it is the one that comes first as written.
    private static function chain(Generator $g, Randomizer $random): array
    {
        $result = $g->fresh();
        $from = ['int', 'string', 'Point'][$random->getInt(0, 2)];
        $sharp = [[$g->of("List<$from>", 1), 20]];
        $php = [$sharp[0][0]];
        $type = $from;
        for ($i = $random->getInt(1, 4); $i > 0; $i--) {
            $item = $g->fresh();
            switch ($random->getInt(0, 4)) {
                case 0: case 1:
                    $next = ['int', 'string', 'Point', 'int'][$random->getInt(0, 3)];
                    $body = $g->around([[$item, $type, false]], static fn (): Ex => $g->of($next, 2));
                    array_push($sharp, ".map($item => ", [$body, 2], ')');
                    $php = ['each(', ...$php, ', ', $g->closed([$item], $body), ')'];
                    $type = $next;
                    break;
                case 2: case 3:
                    $body = $g->around([[$item, $type, false]], static fn (): Ex => $g->of('bool', 2));
                    array_push($sharp, ".filter($item => ", [$body, 2], ')');
                    $php = ['filter(', ...$php, ', ', $g->closed([$item], $body), ')'];
                    break;
                default:
                    array_push($sharp, '.reversed()');
                    $php = ['array_reverse(', ...$php, ')'];
            }
        }
        $item = $g->fresh();
        switch ($random->getInt(0, 5)) {
            case 0:
                $gives = "List<$type>";
                break;
            case 1:
                $gives = 'int';
                $sharp[] = '.count()';
                $php = ['count(', ...$php, ')'];
                break;
            case 2:
                $gives = 'int';
                $body = $g->around([[$item, $type, false]], static fn (): Ex => $g->of('int', 2));
                array_push($sharp, ".sumOf($item => ", [$body, 2], ')');
                $php = ['sumOf(', ...$php, ', ', $g->closed([$item], $body), ')'];
                break;
            case 3:
                $gives = 'bool';
                $called = ['any', 'all'][$random->getInt(0, 1)];
                $body = $g->around([[$item, $type, false]], static fn (): Ex => $g->of('bool', 2));
                array_push($sharp, ".$called($item => ", [$body, 2], ')');
                $php = ["$called(", ...$php, ', ', $g->closed([$item], $body), ')'];
                break;
            case 4:
                $gives = $type;
                $body = $g->around([[$item, $type, false]], static fn (): Ex => $g->of('bool', 2));
                array_push($sharp, ".first($item => ", [$body, 2], ')');
                $php = ['first(', ...$php, ', ', $g->closed([$item], $body), ')'];
                break;
            default:
                $gives = $type;
                $called = ['minBy', 'maxBy'][$random->getInt(0, 1)];
                $body = $g->around([[$item, $type, false]], static fn (): Ex => $g->of('int', 2));
                array_push($sharp, ".$called($item => ", [$body, 2], ')');
                $php = ["$called(", ...$php, ', ', $g->closed([$item], $body), ')'];
        }
        $value = new Ex($gives, 20, $sharp, $php);
        $g->keep($result, $gives, false);

        return self::with([new St(["const $result = ", $value, ';'], ["\$$result = ", $value, ';'])], $g->shows($result, $gives));
    }

    // slices.rs: a part of a list that is only counted and read by index stays where it is.
    private static function parts(Generator $g, Randomizer $random): array
    {
        [$list, $part, $sum, $i] = [$g->fresh(), $g->fresh(), $g->fresh(), $g->fresh()];
        $values = $g->of('List<int>', 1);
        $from = $random->getInt(0, 2);
        $changes = $random->getInt(0, 2);
        $past = $random->getInt(0, 1);
        $sharp = ["let $list = ", $values, ";\nlet $sum = 0;\nconst $part = $list.slice($from);\n"];
        $php = ["\$$list = ", $values, "; \$$sum = 0; \$$part = slice(\$$list, $from); "];
        if ($changes === 1) {
            $sharp[] = "$list" . "[0] = 77;\n";
            $php[] = "put(\$$list, 0, 77); ";
        } elseif ($changes === 2) {
            $sharp[] = "$list.clear();\n";
            $php[] = "\$$list = []; ";
        }
        $sharp[] = "for (let $i = 0; $i < $part.count() + $past; $i++) {\n    $sum += $part" . "[$i] * ($i + 1);\n}";
        $php[] = "for (\$$i = 0; \$$i < count(\$$part) + $past; \$$i++) { \$$sum = add(\$$sum, mul(at(\$$part, \$$i), \$$i + 1)); }";
        $g->keep($list, 'List<int>');
        $g->keep($sum, 'int');

        return self::with([new St($sharp, $php)], $g->shows($sum, 'int'), $g->shows($list, 'List<int>'));
    }

    // views.rs: a part of a text is compared and joined as bytes, where each character is one.
    private static function views(Generator $g, Randomizer $random): array
    {
        [$text, $found, $at, $out] = [$g->fresh(), $g->fresh(), $g->fresh(), $g->fresh()];
        $value = $g->of('string', 2);
        $word = $g->hidden($g->literal('string'));
        $length = $random->getInt(0, 3);
        $past = $random->getInt(0, 1);
        $st = self::st(
            ["let $text = ", $value, ";\nlet $found = 0;\nlet $out = \"\";\nfor (let $at = 0; $at + $length <= $text.length() + $past; $at++) {\n    if ($text.substring($at, $at + $length) == ", $word, ") { $found += 1; }\n    $out += $text.substring($at, $at + $length) + \"|\";\n}"],
            ["\$$text = ", $value, "; \$$found = 0; \$$out = ''; for (\$$at = 0; \$$at + $length <= length(\$$text) + $past; \$$at++) { if (substring(\$$text, \$$at, \$$at + $length) === ", $word, ") { \$$found++; } \$$out .= substring(\$$text, \$$at, \$$at + $length) . '|'; }"],
        );
        $g->keep($text, 'string');
        $g->keep($found, 'int');
        $g->keep($out, 'string');

        return self::with([$st], $g->shows($found, 'int'), $g->shows($out, 'string'));
    }

    // splice.rs: a text that takes its own place with a part changed moves only what stands after it.
    private static function splice(Generator $g, Randomizer $random): array
    {
        [$text, $at, $before, $to] = [$g->fresh(), $g->fresh(), $g->fresh(), $g->fresh()];
        $value = $g->of('string', 2);
        $word = $g->of('string', 1);
        $place = $g->of('int', 1);
        $skips = $random->getInt(0, 2);
        $shares = $random->getInt(0, 1) === 1;
        $st = self::st(
            ["let $text = ", $value, ";\nconst $at = ", $place, ";\nconst $to = $at + $skips;\n" . ($shares ? "const $before = $text;\n" : '') . "$text = $text.substring(0, $at) + ", $word, " + $text.substring($to);"],
            ["\$$text = ", $value, "; \$$at = ", $place, "; \$$to = add(\$$at, $skips);" . ($shares ? " \$$before = \$$text;" : '') . " \$$text = cat(substring(\$$text, 0, \$$at), ", $word, ", substring(\$$text, \$$to));"],
        );
        $g->keep($text, 'string');
        if ($shares) {
            $g->keep($before, 'string', false);
        }

        return self::with([$st], $g->shows($text, 'string'), $shares ? $g->shows($before, 'string') : null);
    }

    // characters.rs and letters.rs: one character as a number, and all of them as one text.
    private static function letters(Generator $g, Randomizer $random): array
    {
        [$letters, $at, $letter, $kinds] = [$g->fresh(), $g->fresh(), $g->fresh(), $g->fresh()];
        $value = $g->of('string', 2);
        $past = $random->getInt(0, 5) === 0 ? 1 : 0;
        [$sharp, $php] = [['isDigit', 'digit'], ['isLetter', 'letter']][$random->getInt(0, 1)];
        $g->keep($letter, 'string', false);
        $extra = $g->of('string', 1);
        $st = self::st(
            ["const $letters = ", $value, ".characters();\nlet $kinds = \"\";\nfor (let $at = 0; $at < $letters.count() + $past; $at++) {\n    const $letter = $letters" . "[$at];\n    if ($letter == Hide.word(\"(\", 0) || $letter == Hide.word(\"é\", 0)) {\n        $kinds += \"<\";\n    } else if ($letter.$sharp()) {\n        $kinds += $letter;\n    } else {\n        $kinds += `\${{$letter}.length()}` + ", $extra, ";\n    }\n}"],
            ["\$$letters = characters(", $value, "); \$$kinds = ''; for (\$$at = 0; \$$at < count(\$$letters) + $past; \$$at++) { \$$letter = at(\$$letters, \$$at); if (\$$letter === '(' || \$$letter === 'é') { \$$kinds .= '<'; } elseif ($php(\$$letter)) { \$$kinds .= \$$letter; } else { \$$kinds .= cat(length(\$$letter), ", $extra, "); } } \$$letter ??= '';"],
        );
        // Where the source is a template or a literal, `.characters()` needs it as one value.
        $st->sharp[1] = new Ex('string', 20, ['(', [$value, 0], ')'], [$value]);
        $g->keep($kinds, 'string');

        return self::with([new St([...$st->sharp], $st->php)], $g->shows($kinds, 'string'));
    }

    // chosen.rs and joined.rs: each branch adds its own part to the text.
    private static function branches(Generator $g, Randomizer $random): array
    {
        [$text, $i] = [$g->fresh(), $g->fresh()];
        $start = $g->of('string', 1);
        $g->keep($i, 'int', false);
        $g->keep($text, 'string');
        $test = $g->of('bool', 2);
        [$a, $b] = [$g->of('string', 2), $g->of('string', 2)];
        $self = $random->getInt(0, 2) === 0 ? " + $text" : '';
        $st = self::st(
            ["let $text = ", $start, ";\nfor (let $i = 0; $i < 3; $i++) {\n    $text += (this.sure(", $test, ') ? ', new Ex('string', 20, ['(', [$a, 0], ')'], [$a]), ' : ', new Ex('string', 20, ['(', [$b, 0], ')'], [$b]), ")$self;\n}"],
            self::fixed(["\$$text = ", $start, "; for (\$$i = 0; \$$i < 3; \$$i++) { \$$text = cat(\$$text, (", $test, ' ? ', $a, ' : ', $b, ')' . ($self === '' ? '' : ", \$$text") . '); }'], $i),
        );
        $g->forget($i);

        return self::with([$st], $g->shows($text, 'string'));
    }

    // choices.rs: a local given one of two objects.
    private static function choices(Generator $g, Randomizer $random): ?array
    {
        [$a, $b] = [$g->pick('Node'), $g->pick('Node')];
        if ($a === null || $b === null) {
            return null;
        }
        $at = $g->fresh();
        $test = $g->of('bool', 2);
        $by = $g->of('int', 2);
        $st = self::st(
            ["let $at = ", new Ex('bool', 20, ['(', [$test, 0], ')'], [$test]), " ? $a : $b;\n$at.value += ", $by, ";\n$at = $at.push(new Node(5));\n$at.next = null;"],
            ["\$$at = ", new Ex('bool', 20, [], ['(', $test, ')']), " ? \$$a : \$$b; \${$at}->value = add(\${$at}->value, ", $by, "); \$$at = \${$at}->push(new Node(5)); \${$at}->next = null;"],
        );
        $g->keep($at, 'Node');

        return self::with([$st], $g->shows($at, 'Node'), $g->shows($a, 'Node'), $g->shows($b, 'Node'));
    }

    // steady.rs and borrow.rs: a local goes along a chain whose links the loop changes.
    private static function walked(Generator $g, Randomizer $random): array
    {
        [$head, $at, $sum, $i, $next] = [$g->fresh(), $g->fresh(), $g->fresh(), $g->fresh(), $g->fresh()];
        $value = $g->of('int', 1);
        $cut = $random->getInt(0, 3);
        $links = [
            ['', ''],
            ["    if ($sum > 2) { $at.next = null; }\n", "if (\$$sum > 2) { \${$at}->next = null; }"],
            ["    $head.next = null;\n", "\${$head}->next = null;"],
            ["    $head = new Node($sum);\n", "\$$head = new Node(\$$sum);"],
        ];
        $st = self::st(
            ["let $head = new Node(", $value, ");\nfor (let $i = 0; $i < 4; $i++) { $head = $head.push(new Node($i)); }\nNode? $at = $head;\nlet $sum = 0;\nwhile ($at != null) {\n    const $next = $at.next;\n{$links[$cut][0]}    $sum += $at.value % 1000;\n    $at = $next;\n}"],
            ["\$$head = new Node(", $value, "); for (\$$i = 0; \$$i < 4; \$$i++) { \$$head = \${$head}->push(new Node(\$$i)); } \$$at = \$$head; \$$sum = 0; while (\$$at !== null) { \$$next = \${$at}->next; {$links[$cut][1]} \$$sum = add(\$$sum, mod(\${$at}->value, 1000)); \$$at = \$$next; }"],
        );
        $g->keep($head, 'Node');
        $g->keep($sum, 'int');

        return self::with([$st], $g->shows($sum, 'int'), $g->shows($head, 'Node'));
    }

    // pairs.rs: two locals of a loop that may name one object.
    private static function aliases(Generator $g, Randomizer $random): array
    {
        [$list, $i, $j, $a, $b, $one] = [$g->fresh(), $g->fresh(), $g->fresh(), $g->fresh(), $g->fresh(), $g->fresh()];
        [$first, $second] = [$g->of('int', 1), $g->of('int', 1)];
        $twice = $random->getInt(0, 1) === 1;
        $from = $random->getInt(0, 1) === 1 ? "$i + 1" : '0';
        $fromPhp = $from === '0' ? '0' : "\$$i + 1";
        $st = self::st(
            ["const $one = new Node(", $first, ");\nList<Node> $list = [$one, new Node(", $second, '), ' . ($twice ? $one : 'new Node(3)') . "];\nfor (let $i = 0; $i < $list.count(); $i++) {\n    const $a = $list" . "[$i];\n    for (let $j = $from; $j < $list.count(); $j++) {\n        const $b = $list" . "[$j];\n        $a.value = $a.value % 1000 + $b.value % 1000;\n        $b.value = $b.value % 1000 - $a.value % 1000;\n        $a.value += $b.value;\n    }\n}"],
            ["\$$one = new Node(", $first, "); \$$list = [\$$one, new Node(", $second, '), ' . ($twice ? "\$$one" : 'new Node(3)') . "]; for (\$$i = 0; \$$i < 3; \$$i++) { \$$a = \$$list" . "[\$$i]; for (\$$j = $fromPhp; \$$j < 3; \$$j++) { \$$b = \$$list" . "[\$$j]; \${$a}->value = \${$a}->value % 1000 + \${$b}->value % 1000; \${$b}->value = \${$b}->value % 1000 - \${$a}->value % 1000; \${$a}->value += \${$b}->value; } }"],
        );
        $g->keep($list, 'List<Node>');

        return self::with([$st], $g->shows($list, 'List<Node>'));
    }

    // borrow.rs and alone.rs: what was read from a field stays as it was, whatever the field takes later.
    private static function borrowed(Generator $g, Randomizer $random): ?array
    {
        $node = $g->pick('Node');
        if ($node === null) {
            return null;
        }
        $held = $g->fresh();
        $value = $g->of('int', 2);
        [$sharp, $php] = [
            [["$node.items.add(", ');'], ["\${$node}->items[] = ", ';']],
            [["$node.add(", ');'], ["\${$node}->add(", ');']],
            [["$node.items = [", '];'], ["\${$node}->items = [", '];']],
            [["$node.items.insert(0, ", ');'], ["insert(\${$node}->items, 0, ", ');']],
        ][$random->getInt(0, 3)];
        $label = $g->fresh();
        $st = self::st(
            ["const $held = $node.items;\nconst $label = $node.label;\n$node.label = `n\${{$node}.value}`;\n" . $sharp[0], $value, $sharp[1]],
            ["\$$held = \${$node}->items; \$$label = \${$node}->label; \${$node}->label = 'n' . \${$node}->value; " . $php[0], $value, $php[1]],
        );
        $g->keep($held, 'List<int>', false);
        $g->keep($label, 'string?', false);

        return self::with([$st], $g->shows($held, 'List<int>'), $g->shows($label, 'string?'), $g->shows($node, 'Node'));
    }

    // constant.rs: a literal is made once, so a change of it changes a copy.
    private static function constants(Generator $g, Randomizer $random): array
    {
        [$i, $list, $all, $map] = [$g->fresh(), $g->fresh(), $g->fresh(), $g->fresh()];
        $g->keep($i, 'int', false);
        $item = $g->of('int', 2);
        $change = [["$list.add(", ');', "\$$list" . '[] = ', ';'], ["$list" . '[1] = ', ';', "put(\$$list, 1, ", ');'], ["$list.insert(0, ", ');', "insert(\$$list, 0, ", ');']][$random->getInt(0, 2)];
        $st = self::st(
            ["List<List<int>> $all = [];\nlet $map = \"\";\nfor (let $i = 0; $i < 3; $i++) {\n    List<int> $list = [1, 2, 3];\n    {$change[0]}", $item, $change[1] . "\n    $all.add($list);\n    Map<string, int> counts = [\"a\": 1, \"b\": 2];\n    counts[`k\${{$i}}`] = $i;\n    counts.remove(Hide.word(\"a\", 0));\n    $map += `\${counts.count()}`;\n}"],
            self::fixed(["\$$all = []; \$$map = ''; for (\$$i = 0; \$$i < 3; \$$i++) { \$$list = [1, 2, 3]; {$change[2]}", $item, $change[3] . " \$$all" . "[] = \$$list; \$$map .= 2; }"], $i),
        );
        $g->forget($i);
        $g->keep($all, 'List<List<int>>');
        $g->keep($map, 'string');

        return self::with([$st], $g->shows($all, 'List<List<int>>'), $g->shows($map, 'string'));
    }

    // kept.rs: a loop over a list the body changes reads the list as it stood.
    private static function changesWhileRead(Generator $g, Randomizer $random): array
    {
        [$list, $item, $count] = [$g->fresh(), $g->fresh(), $g->fresh()];
        $value = $g->of('List<int>', 1);
        $field = $random->getInt(0, 1) === 1;
        $change = $random->getInt(0, 3);
        [$place, $placePhp] = $field ? ["$list.items", "\${$list}->items"] : [$list, "\$$list"];
        $changes = [
            ["$place.add($item);", "{$placePhp}[] = \$$item;"],
            ["$place.clear();", "$placePhp = [];"],
            ["if ($place.count() > 1) { $place.removeAt(0); }", "if (count($placePhp) > 1) { removeAt($placePhp, 0); }"],
            ["$place = [$item];", "$placePhp = [\$$item];"],
        ][$change];
        $st = self::st(
            [$field ? "const $list = new Node(0);\n$place = " : "let $place = ", $value, ";\nlet $count = 0;\nfor (const $item of $place) {\n    $changes[0]\n    $count += $item % 100;\n}"],
            [$field ? "\$$list = new Node(0); $placePhp = " : "$placePhp = ", $value, "; \$$count = 0; foreach ($placePhp as \$$item) { $changes[1] \$$count += \$$item % 100; }"],
        );
        $g->keep($list, $field ? 'Node' : 'List<int>', !$field);
        $g->keep($count, 'int');

        return self::with([$st], $g->shows($count, 'int'), $g->shows($list, $field ? 'Node' : 'List<int>'));
    }

    // measured.rs: a loop cuts a text from its front.
    private static function cuts(Generator $g, Randomizer $random): array
    {
        [$rest, $out, $turns] = [$g->fresh(), $g->fresh(), $g->fresh()];
        $value = $g->of('string', 2);
        $by = $random->getInt(1, 2);
        $early = $random->getInt(0, 1) === 1 ? "$rest.startsWith(\"b\")" : "$rest.length() < $by";
        $earlyPhp = str_contains($early, 'starts') ? "str_starts_with(\$$rest, 'b')" : "length(\$$rest) < $by";
        $st = self::st(
            ["let $rest = ", $value, ";\nlet $out = \"\";\nlet $turns = 0;\nwhile ($rest.isNotEmpty() && $turns < 50) {\n    $turns += 1;\n    if ($early) { break; }\n    $out = $rest.substring(0, 1) + $out;\n    $rest = $rest.substring($by);\n}"],
            ["\$$rest = ", $value, "; \$$out = ''; \$$turns = 0; while (\$$rest !== '' && \$$turns < 50) { \$$turns++; if ($earlyPhp) { break; } \$$out = substring(\$$rest, 0, 1) . \$$out; \$$rest = substring(\$$rest, $by); }"],
        );
        $g->keep($rest, 'string');
        $g->keep($out, 'string');

        return self::with([$st], $g->shows($rest, 'string'), $g->shows($out, 'string'));
    }

    // lists.rs: a list of lists changes through its place, and a copy of it doesn't.
    private static function grid(Generator $g, Randomizer $random): array
    {
        [$grid, $row, $other, $i] = [$g->fresh(), $g->fresh(), $g->fresh(), $g->fresh()];
        $value = $g->of('List<int>', 1);
        $item = $g->of('int', 1);
        $times = $random->getInt(1, 3);
        $st = self::st(
            ["const $row = ", $value, ";\nList<List<int>> $grid = [$row, $row, [9]];\nconst $other = $grid;\nfor (let $i = 0; $i < $times; $i++) {\n    $grid" . "[$i].add(", $item, ");\n    $grid" . "[$i][0] += $i;\n    $grid" . '[2] = ' . "$grid" . "[$i];\n}"],
            ["\$$row = ", $value, "; \$$grid = [\$$row, \$$row, [9]]; \$$other = \$$grid; for (\$$i = 0; \$$i < $times; \$$i++) { \$$grid" . "[\$$i][] = ", $item, "; put(\$$grid" . "[\$$i], 0, add(at(\$$grid" . "[\$$i], 0), \$$i)); \$$grid" . '[2] = ' . "\$$grid" . "[\$$i]; }"],
        );
        $g->keep($row, 'List<int>', false);
        $g->keep($grid, 'List<List<int>>');
        $g->keep($other, 'List<List<int>>', false);

        return self::with([$st], $g->shows($grid, 'List<List<int>>'), $g->shows($other, 'List<List<int>>'), $g->shows($row, 'List<int>'));
    }

    // packed.rs and entries.rs: sets and maps whose keys are fields.
    private static function sets(Generator $g, Randomizer $random): array
    {
        $type = ['int', 'string', 'Point'][$random->getInt(0, 2)];
        [$set, $item, $added, $out] = [$g->fresh(), $g->fresh(), $g->fresh(), $g->fresh()];
        $values = $g->of("List<$type>", 2);
        $more = $g->of("List<$type>", 1);
        $gone = $g->of($type, 1);
        $st = self::st(
            ["Set<$type> $set = ", new Ex('', 20, ['(', [$values, 0], ')'], [$values]), ".toSet();\nlet $added = 0;\nfor (const $item of ", $more, ") {\n    if ($set.add($item)) { $added += 1; }\n}\nif ($set.remove(", $gone, ")) { $added += 100; }\nconst $out = $set.toList();"],
            ["\$$set = group(...", $values, "); \$$added = 0; foreach (", $more, " as \$$item) { if (!isset(\$$set" . "[key(\$$item)])) { \$$added++; } \$$set" . "[key(\$$item)] ??= \$$item; } if (drop(\$$set, ", $gone, ")) { \$$added += 100; } \$$out = array_values(\$$set);"],
        );
        $g->keep($added, 'int');
        $g->keep($out, "List<$type>", false);

        return self::with([$st], $g->shows($added, 'int'), $g->shows($out, "List<$type>"));
    }

    // flat.rs: a struct that holds a struct in a list, a map and a field, which code changes and compares.
    private static function keyed(Generator $g, Randomizer $random): array
    {
        [$map, $point, $tag, $total] = [$g->fresh(), $g->fresh(), $g->fresh(), $g->fresh()];
        $points = $g->of('List<Point>', 2);
        $name = $g->of('string', 1);
        $n = $g->of('int', 1);
        $st = self::st(
            ["Map<Point, Tag> $map = [:];\nlet $total = 0;\nfor (const $point of ", $points, ") {\n    const $tag = $map" . "[$point] ?? new Tag(", $name, ', ', $n, ", $point);\n    $map" . "[$point] = $tag with { n: $tag.n % 1000 + 1, at: $tag.at.moved(1, 0) };\n    $total += $map.count();\n}\nfor (const [$point, $tag] of $map) {\n    $total += $tag.n + ($tag.at.x - $point.x) * 10;\n}"],
            ["\$$map = []; \$$total = 0; foreach (", $points, " as \$$point) { \$$tag = get(\$$map, \$$point) ?? new Tag(", $name, ', ', $n, ", \$$point); set(\$$map, \$$point, \${$tag}->with(n: \${$tag}->n % 1000 + 1, at: \${$tag}->at->moved(1, 0))); \$$total = add(\$$total, count(\$$map)); } foreach (\$$map as [\$$point, \$$tag]) { \$$total = add(\$$total, add(\${$tag}->n, mul(sub(\${$tag}->at->x, \${$point}->x), 10))); }"],
        );
        $g->keep($total, 'int');

        return self::with([$st], $g->shows($total, 'int'));
    }

    // fixed.rs and given.rs: a function value in a field, always one lambda or one of two.
    private static function cells(Generator $g, Randomizer $random): array
    {
        [$a, $b, $held, $by, $sum] = [$g->fresh(), $g->fresh(), $g->fresh(), $g->fresh(), $g->fresh()];
        $first = $g->around([[$held, 'int', false], [$by, 'int', false]], static fn (): Ex => $g->of('int', 2));
        $second = $g->around([[$held, 'int', false], [$by, 'int', false]], static fn (): Ex => $g->of('int', 2));
        $start = $g->of('int', 1);
        $st = self::st(
            ["const $a = new Cell(($held, $by) => ", new Ex('int', 20, ['(', [$first, 0], ')'], [$first]), ', ', $start, ");\nconst $b = new Cell((int $held, int $by) => ", new Ex('int', 20, ['(', [$second, 0], ')'], [$second]), ", 2);\nlet $sum = $a.step(3);\n$sum = $sum % 1000 + $b.step($sum) % 1000;\n$sum += $a.step($b.held) % 1000;"],
            ["\$$a = new Cell(", $g->closed([$held, $by], $first), ', ', $start, "); \$$b = new Cell(", $g->closed([$held, $by], $second), ", 2); \$$sum = \${$a}->step(3); \$$sum = add(mod(\$$sum, 1000), mod(\${$b}->step(\$$sum), 1000)); \$$sum = add(\$$sum, mod(\${$a}->step(\${$b}->held), 1000));"],
        );
        $g->keep($sum, 'int');

        return self::with([$st], $g->shows($sum, 'int'));
    }

    private static function nodes(Generator $g, Randomizer $random): array
    {
        [$list, $item, $sum] = [$g->fresh(), $g->fresh(), $g->fresh()];
        $value = $g->of('int', 1);
        $by = $g->of('int', 1);
        $st = self::st(
            ["List<Node> $list = [new Node(", $value, "), new Node(2)];\n$list.add($list" . "[0]);\nlet $sum = 0;\nfor (const $item of $list) {\n    $sum += $item.add(", $by, ") % 1000;\n    if ($item === $list" . "[0]) { $sum += 10; }\n}\n$list.removeAt(0);\n$sum += $list" . '[1].items.count() + ' . "$list" . '[1].total() % 1000;'],
            ["\$$list = [new Node(", $value, "), new Node(2)]; \$$list" . "[] = \$$list" . "[0]; \$$sum = 0; foreach (\$$list as \$$item) { \$$sum = add(\$$sum, mod(\${$item}->add(", $by, "), 1000)); if (\$$item === \$$list" . "[0]) { \$$sum += 10; } } removeAt(\$$list, 0); \$$sum = add(\$$sum, add(count(\$$list" . "[1]->items), mod(\$$list" . '[1]->total(), 1000)));'],
        );
        $g->keep($list, 'List<Node>');
        $g->keep($sum, 'int');

        return self::with([$st], $g->shows($sum, 'int'), $g->shows($list, 'List<Node>'));
    }

    // paused.rs and coroutine.rs: a loop over a method with `yield`, left early, whose `finally` runs.
    private static function yields(Generator $g, Randomizer $random): array
    {
        [$item, $sum, $log] = [$g->fresh(), $g->fresh(), $g->fresh()];
        $from = $g->of('List<int>', 1);
        $stop = $g->of('int', 1);
        $method = ['plain', 'guarded', 'nested'][$random->getInt(0, 2)];
        $leave = ['break;', 'continue;'][$random->getInt(0, 1)];
        $st = self::st(
            ["const $log = new Node(0);\nlet $sum = 0;\nfor (const $item of Streams.$method(", $from, ", $log)) {\n    if ($item == ", $stop, ") { $leave }\n    $sum = $sum % 1000 * 3 + $item % 1000;\n}\n$sum += $log.items.count();"],
            ["\$$log = new Node(0); \$$sum = 0; foreach (Streams::$method(", $from, ", \$$log) as \$$item) { if (\$$item === ", $stop, ") { $leave } \$$sum = \$$sum % 1000 * 3 + \$$item % 1000; } gone(); \$$sum = add(\$$sum, count(\${$log}->items));"],
        );
        $g->keep($sum, 'int');
        $g->keep($log, 'Node', false);

        return self::with([$st], $g->shows($sum, 'int'), $g->shows($log, 'Node'));
    }

    // joined.rs: a method that only joins, called inside a longer text.
    private static function escapes(Generator $g, Randomizer $random): array
    {
        [$text, $letter] = [$g->fresh(), $g->fresh()];
        $value = $g->of('string', 2);
        $n = $g->of('int', 2);
        $st = self::st(
            ["let $text = \"\";\nfor (const $letter of ", new Ex('string', 20, ['(', [$value, 0], ')'], [$value]), ".characters()) {\n    $text += Streams.escape($letter);\n}\n$text = `<\${Streams.pair($text, ", new Ex('int', 20, [[$n, 0]], [$n]), ")} \${{$text}}>`;"],
            ["\$$text = ''; foreach (characters(", $value, ") as \$$letter) { \$$text .= Streams::escape(\$$letter); } \$$text = '<' . Streams::pair(\$$text, ", $n, ") . ' ' . \$$text . '>';"],
        );
        $g->keep($text, 'string');

        return self::with([$st], $g->shows($text, 'string'));
    }

    // ends.rs: a value moves at its last read, which another read of it in the same statement follows.
    private static function held(Generator $g, Randomizer $random): array
    {
        [$list, $both] = [$g->fresh(), $g->fresh()];
        $value = $g->of('List<int>', 1);
        $item = $g->of('int', 1);
        $st = self::st(
            ["const $list = ", $value, ";\nconst $both = Streams.both($list, Streams.added($list, ", $item, '), $list);'],
            ["\$$list = ", $value, "; \$$both = Streams::both(\$$list, Streams::added(\$$list, ", $item, "), \$$list);"],
        );
        $st->sharp[4] = "), $list);";
        $g->keep($both, 'List<int>', false);

        return self::with([$st], $g->shows($both, 'List<int>'));
    }

    // ranges.rs and loops.cpp: counters whose bounds the code says, near where an int ends.
    private static function counted(Generator $g, Randomizer $random): array
    {
        [$i, $sum, $at] = [$g->fresh(), $g->fresh(), $g->fresh()];
        $start = $g->of('int', 1);
        $g->keep($sum, 'int');
        $base = ['Int.MAX - 3', 'Int.MIN + 2', '2147483646', '-2147483647', '254', '0'][$random->getInt(0, 5)];
        $basePhp = str_replace(['Int.MAX', 'Int.MIN'], ['PHP_INT_MAX', 'PHP_INT_MIN'], $base);
        $step = [1, 2, 3, -1][$random->getInt(0, 3)];
        $factor = [1, 2, 3, 7][$random->getInt(0, 3)];
        $st = self::st(
            ["let $sum = ", $start, ";\nlet $at = $base;\nfor (let $i = 0; $i < 6; $i++) {\n    $at += $step;\n    $sum = ($sum ^ $at) % 1000 + $at / 3 * $factor - ($i - 3) * $i;\n}"],
            ["\$$sum = ", $start, "; \$$at = $basePhp; for (\$$i = 0; \$$i < 6; \$$i++) { \$$at = add(\$$at, $step); \$$sum = sub(add(mod(\$$sum ^ \$$at, 1000), mul(div(\$$at, 3), $factor)), (\$$i - 3) * \$$i); }"],
        );

        return self::with([$st], $g->shows($sum, 'int'));
    }

    // narrow.rs: fields and elements of few bytes, at the last number those hold.
    private static function narrowed(Generator $g, Randomizer $random): array
    {
        [$list, $i, $sum] = [$g->fresh(), $g->fresh(), $g->fresh()];
        $edge = [250, 2147483640, -2147483640, 120, 65530][$random->getInt(0, 4)];
        $count = $random->getInt(3, 12);
        $divisor = $g->of('int', 1);
        $st = self::st(
            ["List<int> $list = [];\nlet $sum = 0;\nfor (let $i = 0; $i < $count; $i++) {\n    $list.add($edge + $i);\n}\n$list" . "[0] = $list" . "[0] - 2 * $count;\nfor (const $i of $list) {\n    $sum += $i % 1000 - $i / (1 + (", $divisor, " & 7));\n}\n$list.insert(1, $sum);"],
            ["\$$list = []; \$$sum = 0; for (\$$i = 0; \$$i < $count; \$$i++) { \$$list" . "[] = $edge + \$$i; } \$$list" . "[0] -= 2 * $count; foreach (\$$list as \$$i) { \$$sum = add(\$$sum, sub(mod(\$$i, 1000), div(\$$i, add(1, band(", $divisor, ", 7))))); } insert(\$$list, 1, \$$sum);"],
        );
        $g->keep($list, 'List<int>');

        return self::with([$st], $g->shows($list, 'List<int>'));
    }

    // A `finally` that runs on each way out of its `try`.
    private static function finals(Generator $g, Randomizer $random): array
    {
        [$log, $i, $by] = [$g->fresh(), $g->fresh(), $g->fresh()];
        $divisor = $g->of('int', 2);
        $way = ['break;', 'continue;', "$log += \"w\";"][$random->getInt(0, 2)];
        $wayPhp = str_starts_with($way, $log) ? "\$$log .= 'w';" : $way;
        $st = self::st(
            ["let $log = \"\";\nconst $by = ", $divisor, ";\nfor (let $i = -1; $i < 3; $i++) {\n    try {\n        if ($i == 1) { $way }\n        $log += `\${10 / ($i * $by)},`;\n    } catch (DivideByZeroException) {\n        $log += \"z\";\n        if ($i == 0) { $way }\n    } finally {\n        $log += \"f\";\n    }\n    $log += \"e\";\n}"],
            ["\$$log = ''; \$$by = ", $divisor, "; for (\$$i = -1; \$$i < 3; \$$i++) { try { if (\$$i === 1) { $wayPhp } \$$log .= cat(div(10, mul(\$$i, \$$by)), ','); } catch (DivideByZeroException) { \$$log .= 'z'; if (\$$i === 0) { $wayPhp } } finally { \$$log .= 'f'; } \$$log .= 'e'; }"],
        );
        $g->keep($log, 'string');

        return self::with([$st], $g->shows($log, 'string'));
    }

    private static function statics(Generator $g, Randomizer $random): array
    {
        [$before, $after] = [$g->fresh(), $g->fresh()];
        $value = $g->of('int', 2);
        $st = self::st(
            ["const $before = Streams.seen;\nStreams.seen.add(", $value, ");\nStreams.last = Streams.seen.last();\nconst $after = Streams.seen.count() - $before.count() + Streams.last % 1000;"],
            ["\$$before = Streams::\$seen; Streams::\$seen[] = ", $value, "; Streams::\$last = last(Streams::\$seen); \$$after = count(Streams::\$seen) - count(\$$before) + Streams::\$last % 1000;"],
        );
        $g->keep($after, 'int', false);

        return self::with([$st], $g->shows($after, 'int'));
    }

    // entries.rs: a map that changes while a copy of it is read, and keys that come back.
    private static function mapped(Generator $g, Randomizer $random): array
    {
        [$map, $key, $n, $out] = [$g->fresh(), $g->fresh(), $g->fresh(), $g->fresh()];
        $value = $g->of('Map<string, int>', 0);
        $more = $g->of('string', 1);
        $st = self::st(
            ["Map<string, int> $map = ", $value, ";\nlet $out = \"\";\nfor (const [$key, $n] of $map) {\n    $map.remove(Hide.word($key, 0));\n    $map" . "[$key + ", $g->hidden($more), "] = $n % 1000 + 1;\n    $out += `\${{$key}}=\${{$n}};`;\n}\n$map" . '[Hide.word("z", 0)] = (' . "$map" . '[Hide.word("z", 0)] ?? 0) + 1;'],
            ["\$$map = ", $value, "; \$$out = ''; foreach (\$$map as [\$$key, \$$n]) { drop(\$$map, \$$key); set(\$$map, \$$key . ", $more, ", \$$n % 1000 + 1); \$$out .= \"{\$$key}={\$$n};\"; } set(\$$map, 'z', (get(\$$map, 'z') ?? 0) + 1);"],
        );
        $g->keep($map, 'Map<string, int>');
        $g->keep($out, 'string');

        return self::with([$st], $g->shows($map, 'Map<string, int>'), $g->shows($out, 'string'));
    }

    private static function labels(Generator $g, Randomizer $random): array
    {
        [$outer, $i, $j, $sum] = [$g->fresh(), $g->fresh(), $g->fresh(), $g->fresh()];
        $rows = $g->of('List<List<int>>', 1);
        $stop = $random->getInt(-2, 6);
        [$a, $b] = [['break', 'continue'][$random->getInt(0, 1)], ['break', 'continue'][$random->getInt(0, 1)]];
        $st = self::st(
            ["let $sum = 0;\n{$outer}: for (const $i of ", $rows, ") {\n    for (const $j of $i) {\n        try {\n            if ($j == $stop) { $a $outer; }\n            if ($j > 9) { $b; }\n            $sum = $sum % 1000 * 2 + $j;\n        } finally {\n            $sum += 1;\n        }\n    }\n    $sum += 100;\n}"],
            ["\$$sum = 0; foreach (", $rows, " as \$$i) { foreach (\$$i as \$$j) { try { if (\$$j === $stop) { $a 2; } if (\$$j > 9) { $b; } \$$sum = add(\$$sum % 1000 * 2, \$$j); } finally { \$$sum = add(\$$sum, 1); } } \$$sum = add(\$$sum, 100); }"],
        );
        $g->keep($sum, 'int');

        return self::with([$st], $g->shows($sum, 'int'));
    }

    // A lambda changes what it captured, while the code around it reads it.
    private static function captured(Generator $g, Randomizer $random): array
    {
        [$count, $seen, $item, $gives] = [$g->fresh(), $g->fresh(), $g->fresh(), $g->fresh()];
        $list = $g->of('List<int>', 1);
        $start = $g->of('int', 1);
        $body = $g->around([[$item, 'int', false]], static fn (): Ex => $g->of('int', 2));
        $st = self::st(
            ["let $count = ", $start, ";\nList<int> $seen = [];\nconst $gives = ", new Ex('', 20, ['(', [$list, 0], ')'], [$list]), ".map($item => { $count += 1; $seen.add($item); return ", $body, " % 1000 + $count % 1000; });\n$count += $seen.count();"],
            ["\$$count = ", $start, "; \$$seen = []; \$$gives = []; foreach (", $list, " as \$$item) { \$$count = add(\$$count, 1); \$$seen" . "[] = \$$item; \$$gives" . '[] = add(mod(', $body, ", 1000), \$$count % 1000); } \$$count = add(\$$count, count(\$$seen));"],
        );
        $st->sharp[5] = new Ex('int', 20, ['(', [$body, 0], ')'], [$body]);
        $g->keep($count, 'int');
        $g->keep($seen, 'List<int>');
        $g->keep($gives, 'List<int>', false);

        return self::with([new St(array_values($st->sharp), $st->php)], $g->shows($count, 'int'), $g->shows($gives, 'List<int>'), $g->shows($seen, 'List<int>'));
    }

    private static function sorts(Generator $g, Randomizer $random): array
    {
        [$list, $a, $b, $item] = [$g->fresh(), $g->fresh(), $g->fresh(), $g->fresh()];
        $points = $g->of('List<Point>', 2);
        $kind = $random->getInt(0, 2);
        $sharp = ["sortedWith(($a, $b) => $a.x % 3 - $b.x % 3)", "sortedBy($item => [$item.x % 2, $item.y])", "sortedByDescending($item => `\${{$item}.x % 4}`)"][$kind];
        $php = ['with($1, static fn (Point $a, Point $b): int => $a->x % 3 - $b->x % 3)', 'sortedPairs($1, static fn (Point $a): array => [$a->x % 2, $a->y])', 'falling($1, static fn (Point $a): string => (string) ($a->x % 4))'][$kind];
        [$open, $close] = explode('$1', $php);
        $st = self::st(
            ["const $list = ", new Ex('', 20, ['(', [$points, 0], ')'], [$points]), ".$sharp;"],
            ["\$$list = $open", $points, "$close;"],
        );
        $g->keep($list, 'List<Point>', false);

        return self::with([$st], $g->shows($list, 'List<Point>'));
    }

    // numbers.rs and compact.rs: exact numbers in two words until they need more.
    private static function exact(Generator $g, Randomizer $random): array
    {
        [$sum, $i, $text] = [$g->fresh(), $g->fresh(), $g->fresh()];
        $start = ['0.1', '12.50', '-3', '99999999999999999.99', '0.000000001', '922337203685477580.7', '-0.05'][$random->getInt(0, 6)];
        $by = ['0.2', '1.05', '-7', '1000000000', '0.5', '-0.3'][$random->getInt(0, 5)];
        $times = $random->getInt(1, 6);
        $operators = [$random->getInt(0, 2), $random->getInt(0, 2)];
        $names = [['+', 'bcadd'], ['-', 'bcsub'], ['*', 'bcmul']];
        [$a, $b] = [$names[$operators[0]], $names[$operators[1]]];
        $st = self::st(
            ["let $sum = Decimal.parse(\"$start\").unwrap();\nfor (let $i = 0; $i < $times; $i++) {\n    $sum = $sum $a[0] Decimal.parse(\"$by\").unwrap();\n    $sum = $sum $b[0] Decimal.of($i + 1);\n}\nconst $text = $sum.toString() + ($sum < Decimal.of(5) ? \"<\" : \">\") + $sum.round(1).toString();"],
            ["\$$sum = '$start'; for (\$$i = 0; \$$i < $times; \$$i++) { \$$sum = exact('$a[1]', \$$sum, '$by'); \$$sum = exact('$b[1]', \$$sum, (string) (\$$i + 1)); } \$$text = \$$sum . (bccomp(\$$sum, '5', 40) < 0 ? '<' : '>') . rounded(\$$sum);"],
        );
        $g->keep($text, 'string', false);

        return self::with([$st], $g->shows($text, 'string'));
    }

    // sums.rs and flat.rs: cases with data in a list and a map, changed and compared.
    private static function records(Generator $g, Randomizer $random): array
    {
        [$shapes, $shape, $out, $last] = [$g->fresh(), $g->fresh(), $g->fresh(), $g->fresh()];
        $values = $g->of('List<Shape>', 1);
        $other = $g->of('Shape', 1);
        $st = self::st(
            ["List<Shape> $shapes = ", $values, ";\n$shapes.add(", $other, ");\n$shapes.add($shapes" . "[0]);\nlet $out = 0;\nShape $last = Shape.Dot;\nfor (const $shape of $shapes) {\n    if ($shape == $last) { $out += 1000; }\n    if ($shape is Shape.Circle(int radius)) { $out += radius % 100; } else if ($shape is Shape.Many(List<int> many)) { $out += many.count(); } else if ($shape is Shape.Named named) { $out += named.name.length(); }\n    $last = $shape;\n}\n$shapes" . '[0] = ' . "$last;"],
            ["\$$shapes = ", $values, "; \$$shapes" . '[] = ', $other, "; \$$shapes" . "[] = \$$shapes" . "[0]; \$$out = 0; \$$last = Shape::of('Dot'); foreach (\$$shapes as \$$shape) { if (eq(\$$shape, \$$last)) { \$$out += 1000; } if (\${$shape}->case === 'Circle') { \$$out += \${$shape}->of[0] % 100; } elseif (\${$shape}->case === 'Many') { \$$out += count(\${$shape}->of[0]); } elseif (\${$shape}->case === 'Named') { \$$out += length(\${$shape}->of[0]); } \$$last = \$$shape; } \$$shapes" . "[0] = \$$last;"],
        );
        $g->keep($shapes, 'List<Shape>');
        $g->keep($out, 'int');

        return self::with([$st], $g->shows($out, 'int'), $g->shows($shapes, 'List<Shape>'));
    }

    // A change of a list through a call that gives the object, which runs once.
    private static function waits(Generator $g, Randomizer $random): array
    {
        [$node, $got] = [$g->fresh(), $g->fresh()];
        $start = $g->of('int', 1);
        $item = $g->of('int', 1);
        [$sharp, $php] = [
            ['removeLast()', 'removeLast($1)'], ['removeFirst()', 'removeAt($1, 0)'], ['removeAt(1)', 'removeAt($1, 1)'],
            ['set(0, 8)', 'swapped($1, 0, 8)'],
        ][$random->getInt(0, 3)];
        $php = str_replace('$1', "Streams::touched(\$$node)->items", $php);
        $st = self::st(
            ["const $node = new Node(", $start, ");\n$node.items = [1, 2, ", $item, "];\nconst $got = Streams.touched($node).items.$sharp;\nStreams.touched($node).items.add(Streams.touched($node).value % 100);\nStreams.touched($node).items[0] += 5;"],
            ["\$$node = new Node(", $start, "); \${$node}->items = [1, 2, ", $item, "]; \$$got = $php; \$held = Streams::touched(\$$node); \$held->items[] = Streams::touched(\$$node)->value % 100; \$held = Streams::touched(\$$node); put(\$held->items, 0, add(at(\$held->items, 0), 5));"],
        );
        $g->keep($node, 'Node', false);
        $g->keep($got, 'int', false);

        return self::with([$st], $g->shows($got, 'int'), $g->shows($node, 'Node'));
    }

    // extend.rs: what follows the list in the longer one changes the same list before the write.
    private static function reentrant(Generator $g, Randomizer $random): array
    {
        [$node, $list, $change, $next] = [$g->fresh(), $g->fresh(), $g->fresh(), $g->fresh()];
        $start = $g->of('List<int>', 1);
        $by = $g->of('int', 1);
        // `list = [...list, change()]` keeps what `change` adds, as repros/miscompilation says, so no write here is of that form.
        [$write, $writePhp] = [
            [["$node.items.insert(0, $node.add(", '));'], ["\$by = \${$node}->add(", "); insert(\${$node}->items, 0, \$by);"]],
            [["$node.items[0] = $node.add(", ');'], ["\$by = \${$node}->add(", "); put(\${$node}->items, 0, \$by);"]],
            [["$node.items.add($node.add(", '));'], ["\$by = \${$node}->add(", "); \${$node}->items[] = \$by;"]],
            [["$node.items = Streams.added($node.items, $node.add(", '));'], ["\$was = \${$node}->items; \${$node}->items = [...\$was, \${$node}->add(", ')];']],
            [["$node.items = $node.items.map(one => one % 9 + $node.add(", ') % 5);'], ["\${$node}->items = each(\${$node}->items, static fn (\$one) => add(mod(\$one, 9), mod(\${$node}->add(", '), 5)));']],
        ][$random->getInt(0, 4)];
        if ($random->getInt(0, 1) === 1) {
            $st = self::st(
                ["const $node = new Node(1);\n$node.items = ", $start, ";\n$write[0]", $by, $write[1]],
                ["\$$node = new Node(1); \${$node}->items = ", $start, "; $writePhp[0]", $by, $writePhp[1]],
            );
            $g->keep($node, 'Node', false);

            return self::with([$st], $g->shows($node, 'Node'));
        }
        $st = self::st(
            ["let $list = ", $start, ";\nconst $change = (int by) => { $list.add(by); return by; };\nconst $next = [...$list, $change(", $by, "), $list.count()];\n$list.insert(0, $change(", $by, "));\n$list = $next;"],
            ["\$$list = ", $start, "; \$$change = function (\$by) use (&\$$list) { \$$list" . "[] = \$by; return \$by; }; \$$next = [...\$$list, \$$change(", $by, "), count(\$$list)]; \$$change(", $by, "); \$$list = \$$next;"],
        );
        $g->keep($list, 'List<int>');

        return self::with([$st], $g->shows($list, 'List<int>'));
    }

    // divisions.cpp: a number that two loops, one in the other, hand to each other is divided by a literal.
    private static function divided(Generator $g, Randomizer $random): array
    {
        [$n, $i, $j, $sum] = [$g->fresh(), $g->fresh(), $g->fresh(), $g->fresh()];
        $by = [3, 7, 10, 100, 1000, 641][$random->getInt(0, 5)];
        $turns = $random->getInt(1, 60);
        $inner = $random->getInt(1, 4);
        $step = [1, 2, 977][$random->getInt(0, 2)];
        $every = $random->getInt(2, 9);
        $operator = ['/', '%'][$random->getInt(0, 1)];
        $function = $operator === '/' ? 'div' : 'mod';
        $st = self::st(
            ["let $n = 0;\nlet $sum = 0;\nfor (let $i = 0; $i < $turns; $i++) {\n    $sum = ($sum * 3 + $n $operator $by) % 100003;\n    for (let $j = 0; $j < $inner; $j++) {\n        if (($i + $j) % $every == 0) { $n = $j; }\n    }\n    $n += $step;\n}"],
            ["\$$n = 0; \$$sum = 0; for (\$$i = 0; \$$i < $turns; \$$i++) { \$$sum = (\$$sum * 3 + $function(\$$n, $by)) % 100003; for (\$$j = 0; \$$j < $inner; \$$j++) { if ((\$$i + \$$j) % $every === 0) { \$$n = \$$j; } } \$$n += $step; }"],
        );
        $g->keep($sum, 'int');

        return self::with([$st], $g->shows($sum, 'int'));
    }

    // borrow.rs, glance.rs, joined.rs and views.rs: what the left side read of a field stays what it was, though code on
    // the right side writes the field.
    private static function ordered(Generator $g, Randomizer $random): array
    {
        [$node, $out] = [$g->fresh(), $g->fresh()];
        [$start, $by, $word, $text] = [$g->of('int', 1), $g->of('int', 1), $g->of('string', 1), $g->of('string', 1)];
        $head = self::st(
            ["const $node = new Node(", $start, ");\n$node.items = [3, 4];\n$node.label = ", $word, ';'],
            ["\$$node = new Node(", $start, "); \${$node}->items = [3, 4]; \${$node}->label = ", $word, ';'],
        );
        [$type, $sharp, $php] = [
            ['string', ["`\${{$node}.label ?? \"none\"}-\${{$node}.relabel(", $text, ")}-\${{$node}.label ?? \"none\"}`"], ["cat(\${$node}->label ?? 'none', '-', \${$node}->relabel(", $text, "), '-', \${$node}->label ?? 'none')"]],
            ['string', ["($node.label ?? \"\") + $node.relabel(", $text, ") + ($node.label ?? \"\")"], ["cat(\${$node}->label ?? '', \${$node}->relabel(", $text, "), \${$node}->label ?? '')"]],
            ['List<int>', ["Streams.both($node.items, [$node.add(", $by, ")], $node.items)"], ["Streams::both(\${$node}->items, [\${$node}->add(", $by, ")], \${$node}->items)"]],
            ['List<int>', ["[...$node.items, $node.add(", $by, "), ...$node.items]"], ["[...\${$node}->items, \${$node}->add(", $by, "), ...\${$node}->items]"]],
            ['int', ["$node.value * 2 - $node.add(", $by, ") + $node.value"], ["add(sub(mul(\${$node}->value, 2), \${$node}->add(", $by, ")), \${$node}->value)"]],
            ['int', ["$node.items[$node.add(", $by, ") % 2 * 0 + 1] * 10 + $node.items.count()"], ["add(mul(at(\${$node}->items, add(mul(mod(\${$node}->add(", $by, "), 2), 0), 1)), 10), count(\${$node}->items))"]],
            ['bool', ["$node.items == [...$node.items, $node.add(", $by, ')].slice(0, 2)'], ["eq(\${$node}->items, slice([...\${$node}->items, \${$node}->add(", $by, ')], 0, 2))']],
        ][$random->getInt(0, 6)];
        $value = new Ex($type, 0, array_map(static fn (string|Ex $piece): string|array => is_string($piece) ? $piece : [$piece, 0], $sharp), $php);
        $g->keep($out, $type, false);

        return self::with([$head, new St(["const $out = ", $value, ';'], ["\$$out = ", $value, ';'])], $g->shows($out, $type), $g->shows($node, 'Node'));
    }

    // chosen.rs: a method that gives one of a few texts stands in its caller, whose arguments count on.
    private static function picked(Generator $g, Randomizer $random): array
    {
        [$text, $i, $before] = [$g->fresh(), $g->fresh(), $g->fresh()];
        $start = $g->of('int', 1);
        // One that a later argument changes is read too late, as repros/miscompilation says.
        $arguments = [["$i++, $i", "\$$i++, \$$i"], ["++$i, $i--", "++\$$i, \$$i--"]][$random->getInt(0, 1)];
        $st = self::st(
            ["let $i = ", $start, " % 5;\nlet $text = \"<\";\n$text += Streams.pick($arguments[0]);\nconst $before = $text;\n$text += Streams.pick($arguments[0]);\n$text += `\${{$i}}`;"],
            ["\$$i = mod(", $start, ", 5); \$$text = '<'; \$$text .= Streams::pick($arguments[1]); \$$before = \$$text; \$$text .= Streams::pick($arguments[1]); \$$text .= \$$i;"],
        );
        $g->keep($text, 'string');
        $g->keep($before, 'string', false);

        return self::with([$st], $g->shows($text, 'string'), $g->shows($before, 'string'));
    }

    // A compound assignment works its place out once, and reads what the place held before its right side runs.
    private static function compound(Generator $g, Randomizer $random): array
    {
        [$node, $i, $map, $list] = [$g->fresh(), $g->fresh(), $g->fresh(), $g->fresh()];
        [$start, $by, $word] = [$g->of('int', 1), $g->of('int', 1), $g->of('string', 1)];
        [$sharp, $php] = [
            [["$list" . "[$i++] += ", ';'], ["\$at = \$$i++; put(\$$list, \$at, add(at(\$$list, \$at), ", '));']],
            [["$list" . "[$i++] = $i * 10 + ", ' % 7;'], ["\$at = \$$i++; put(\$$list, \$at, add(\$$i * 10, mod(", ', 7)));']],
            [["Streams.touched($node).value += ", ';'], ["\$held = Streams::touched(\$$node); \$held->value = add(\$held->value, ", ');']],
            [["$node.value += $node.add(", ');'], ["\$was = \${$node}->value; \${$node}->value = add(\$was, \${$node}->add(", '));']],
            [["$map" . '[Hide.word("k1", 0)] = (' . "$map" . '[Hide.word("k1", 0)] ?? 0) * 2 + ', ' % 9;'], ["set(\$$map, 'k1', add(mul(get(\$$map, 'k1') ?? 0, 2), mod(", ', 9)));']],
            [["$i = $i++ + ++$i + ", ' % 5;'], ["\$$i = add(add(\$$i++, ++\$$i), mod(", ', 5));']],
        ][$random->getInt(0, 5)];
        $st = self::st(
            ["const $node = new Node(", $start, ");\nlet $i = 0;\nMap<string, int> $map = [\"k1\": 4, \"k2\": 5];\nList<int> $list = [5, 6, 7];\nfor (const turn of [1, 2]) {\n    {$sharp[0]}", $by, "$sharp[1]\n}\n$node.label = `\${{$i}} \${{$map}.count()}`;"],
            ["\$$node = new Node(", $start, "); \$$i = 0; \$$map = map(['k1', 4], ['k2', 5]); \$$list = [5, 6, 7]; foreach ([1, 2] as \$turn) { {$php[0]}", $by, "$php[1] } \${$node}->label = \$$i . ' ' . count(\$$map);"],
        );
        $g->keep($map, 'Map<string, int>');
        $g->keep($list, 'List<int>');

        return self::with([$st], $g->shows($node, 'Node'), $g->shows($map, 'Map<string, int>'), $g->shows($list, 'List<int>'));
    }

    // presence.rs and steady.rs: chains that end at a null, and a null that is written later.
    private static function nullsafe(Generator $g, Randomizer $random): array
    {
        [$a, $b, $out] = [$g->fresh(), $g->fresh(), $g->fresh()];
        [$start, $test, $by] = [$g->of('int', 1), $g->of('bool', 2), $g->of('int', 1)];
        $st = self::st(
            ["const $a = new Node(", $start, ");\nNode? $b = this.sure(", $test, ") ? $a : null;\nlet $out = $b?.next?.value ?? -1;\n$a.next = new Node(", $by, ");\n$out = $out % 1000 + ($b?.next?.value ?? -2) % 1000;\n$out += ($b?.items.count() ?? 7) + ($b?.label?.length() ?? 9);\n$b?.add(3);\nif ($b != null) { $b.next = null; }\n$out += $a.next == null ? 100 : 200;"],
            ["\$$a = new Node(", $start, "); \$$b = same(", $test, ") ? \$$a : null; \$$out = \${$b}?->next?->value ?? -1; \${$a}->next = new Node(", $by, "); \$$out = add(mod(\$$out, 1000), mod(\${$b}?->next?->value ?? -2, 1000)); \$$out = add(\$$out, (\$$b === null ? 7 : count(\${$b}->items)) + (\$$b === null || \${$b}->label === null ? 9 : length(\${$b}->label))); \${$b}?->add(3); if (\$$b !== null) { \${$b}->next = null; } \$$out = add(\$$out, \${$a}->next === null ? 100 : 200);"],
        );
        $g->keep($a, 'Node', false);
        $g->keep($out, 'int');

        return self::with([$st], $g->shows($out, 'int'), $g->shows($a, 'Node'));
    }

    // tags.rs: patterns over lists, numbers and texts, with a `when` that changes nothing it tests.
    private static function matches(Generator $g, Randomizer $random): array
    {
        [$list, $out, $n] = [$g->fresh(), $g->fresh(), $g->fresh()];
        [$values, $number, $word] = [$g->of('List<int>', 2), $g->of('int', 2), $g->of('string', 1)];
        $edge = $random->getInt(-3, 9);
        $st = self::st(
            ["const List<int> $list = ", $values, ";\nconst $n = ", $number, ";\nlet $out = match ($list) {\n    [] => \"none\",\n    [int only] => `one \${only}`,\n    [int first, int last] when first == last => `same \${first}`,\n    [int first, int other] => `\${first} then \${other}`,\n    default => `\${{$list}.count()}`,\n};\n$out += match ($n) {\n    < $edge => \"<\",\n    20 or 21 => \"twenty\",\n    default => `big \${{$n} % 3}`,\n};\n$out += this.sure((", $g->hidden($word), ") == Hide.word(\"a\", 0)) ? \"1\" : \"?\";"],
            ["\$$list = ", $values, "; \$$n = ", $number, "; \$c = count(\$$list); \$$out = \$c === 0 ? 'none' : (\$c === 1 ? 'one ' . \$$list" . "[0] : (\$c > 2 ? (string) \$c : (\$$list" . "[0] === \$$list" . "[1] ? 'same ' . \$$list" . "[0] : \$$list" . "[0] . ' then ' . \$$list" . "[1]))); \$$out .= \$$n < $edge ? '<' : (\$$n === 20 || \$$n === 21 ? 'twenty' : 'big ' . \$$n % 3); \$$out .= (", $word, ") === 'a' ? '1' : '?';"],
        );
        $g->keep($out, 'string');

        return self::with([$st], $g->shows($out, 'string'));
    }

    // Each pass that writes a receiver or an index more than once: code that stands there still runs once.
    private static function once(Generator $g, Randomizer $random): array
    {
        [$node, $out] = [$g->fresh(), $g->fresh()];
        [$start, $by] = [$g->of('int', 1), $g->of('int', 1)];
        [$sharp, $php] = ["Streams.touched($node)", "Streams::touched(\$$node)"];
        $reads = [
            ["$sharp.items.count()", "count({$php}->items)"],
            ["$sharp.items[2]", "at({$php}->items, 2)"],
            ["$sharp.items[$node.add(1) % 2 + 1]", "at({$php}->items, add(mod(\${$node}->add(1), 2), 1))"],
            ["$sharp.items.max()", "greatest({$php}->items)"],
            ["$sharp.items.last()", "last({$php}->items)"],
            ["($sharp.items.getOrNull(9) ?? 5)", "({$php}->items[9] ?? 5)"],
            ["$sharp.items.slice(1).count()", "count(slice({$php}->items, 1))"],
            ["$sharp.items.slice(0, $sharp.items.count() - 1).sumOf(one => one % 10)", "sumOf(slice({$php}->items, 0, count({$php}->items) - 1), static fn (\$one) => \$one % 10)"],
            ["$sharp.items.sumOf(one => one % 10)", "sumOf({$php}->items, static fn (\$one) => \$one % 10)"],
            ["($sharp.items.indexOf(4) ?? -1)", "(indexOf({$php}->items, 4) ?? -1)"],
            ["($sharp.label ?? \"none\").length()", "length({$php}->label ?? 'none')"],
            ["($sharp.label?.length() ?? 3)", "(({$php}->label) === null ? 3 : 5)"],
            ["($sharp.next?.value ?? 8)", "({$php}->next?->value ?? 8)"],
            ["($sharp.items.contains(4) ? 1 : 2)", "(contains({$php}->items, 4) ? 1 : 2)"],
            ["[...$sharp.items, $node.value].count()", "count([...{$php}->items, \${$node}->value])"],
            ["($sharp.value + $sharp.value) % 1000", "mod(add({$php}->value, {$php}->value), 1000)"],
            ["$sharp.items.reversed()[0]", "array_reverse({$php}->items)[0]"],
        ];
        $st = [self::st(
            ["const $node = new Node(", $start, " % 1000);\n$node.items = [3, 4, 5, 6, ", $by, "];\nlet $out = 0;"],
            ["\$$node = new Node(mod(", $start, ", 1000)); \${$node}->items = [3, 4, 5, 6, ", $by, "]; \$$out = 0;"],
        )];
        for ($count = $random->getInt(1, 4); $count > 0; $count--) {
            [$read, $readPhp] = $reads[$random->getInt(0, count($reads) - 1)];
            $st[] = self::st(["$out = $out % 100000 * 7 + $read;"], ["\$$out = add(mul(mod(\$$out, 100000), 7), $readPhp);"]);
        }
        $g->keep($out, 'int');

        return self::with($st, $g->shows($out, 'int'), $g->shows($node, 'Node'));
    }

    // Numbers from texts and back, which the runtime and the constant folder both write.
    private static function parsed(Generator $g, Randomizer $random): array
    {
        [$sum, $one] = [$g->fresh(), $g->fresh()];
        [$a, $b] = [$g->of('int', 2), $g->of('float', 2)];
        $divisor = [1, -1, 2, -2, 3, 7, 10, 16, 641, 1000000007, 4294967297][$random->getInt(0, 10)];
        $shift = $random->getInt(0, 66);
        $st = self::st(
            ["const $one = ", $a, ";\nconst $sum = `\${{$one} / $divisor} \${{$one} % $divisor} \${{$one} % 1000 * 1000 / $divisor} \${{$one} << $shift} \${{$one} >> $shift} \${({$one} & 255) * 3 / 8} \${", $b, '}`;'],
            ["\$$one = ", $a, "; \$$sum = cat(div(\$$one, $divisor), ' ', mod(\$$one, $divisor), ' ', div(mul(mod(\$$one, 1000), 1000), $divisor), ' ', shl(\$$one, $shift), ' ', shr(\$$one, $shift), ' ', div((\$$one & 255) * 3, 8), ' ', ", $b, ');'],
        );
        $g->keep($sum, 'string');

        return self::with([$st], $g->shows($sum, 'string'));
    }
}

# #1038's frozen build: a clone of /Volumes/PHPSharpScratch/frozen with this tree's standard library, built by this
# tree's sharp before `sharp format` (the first fix pass prints every issue, as the build stops at the project shape)
# and after it. Prints each step's php-exception-name count and total, then trashes the clone.
T=$HOME/lanes/engine/tree
F=/Volumes/PHPSharpScratch/frozen
S=$T/sharp/build/darwin-arm64/mago/test-run/sharp
M=$T/sharp/build/darwin-arm64/mago/test-run/mago
[ -f "$F/composer.json" ] || { echo "no frozen project at $F"; exit 1; }
D=$(mktemp -d /Volumes/PHPSharpScratch/r1038.XXXX) || exit 1
cp -cR "$F"/. "$D"/ || exit 1
P=$D/vendor/heyjordanparker/php-sharp-composer
/usr/bin/trash "$P/library" "$P/.sharp" 2>/dev/null
cp -cR "$T/sharp/composer/library" "$P/library" && cp "$T/sharp/composer/composer.json" "$P/composer.json"
echo "$D" > $HOME/lanes/engine/frozen-copy
$T/sharp/build/darwin-arm64/sapi/cli/php $HOME/lanes/engine/fz3.php > /dev/null
sed -i '' '/^minimum-fail-level/d' "$D/mago.toml"
(cd "$P" && "$M" --no-version-check --colors never --threads 8 compile > /dev/null 2>&1)
cd "$D" || exit 1
"$S" --no-version-check --colors never --threads 8 build > $HOME/lanes/engine/f-build-before.log 2>&1
"$S" --no-version-check --colors never --threads 8 format > $HOME/lanes/engine/f-format-1.log 2>&1
"$S" --no-version-check --colors never --threads 8 format --no-extensions > $HOME/lanes/engine/f-format-2.log 2>&1
"$S" --no-version-check --colors never --threads 8 build --no-extensions > $HOME/lanes/engine/f-build-after.log 2>&1
for l in f-build-before f-format-1 f-build-after; do
  f=$HOME/lanes/engine/$l.log
  echo "$l: php-exception-name $(grep -c '^error\[php-exception-name\]' $f), project-shape $(grep -c '^error\[project-shape\]' $f), $(grep -E '^error: found|PHP# files were refused' $f | tail -1)"
done
/usr/bin/trash "$D"

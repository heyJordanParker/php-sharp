# Times each test module of sharp/mago's root tests that runs an extension host, on this tree's built test binary.
cd $HOME/lanes/engine/tree/sharp/mago || exit 1
B=$(for b in $(ls -t ../build/darwin-arm64/mago/debug/deps/mago-* | grep -v '\.d$'); do $b --list 2>/dev/null | grep -q '^compile::' && echo $b && break; done)
for m in external_analyzer_entry_points external_analyzer_invocation external_analyzer_lifecycle external_analyzer_refinement external_analyzer_scan external_analyzer_wire external_linter external_worker_reduction scoped_check; do
  echo "$m | $(timeout 120 taskpolicy -c utility $B --test-threads 6 "$m::" 2>&1 | grep '^test result')"
done
echo "compile, 44 host tests | $(timeout 150 taskpolicy -c utility $B --test-threads 6 $(sed 's/^/compile::/' $HOME/lanes/engine/l531-hosttests.txt) 2>&1 | grep '^test result')"

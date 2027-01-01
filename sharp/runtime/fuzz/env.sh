# What each build of these fuzzers reads: `. env.sh`, in this folder. SHARP_FUZZ_LLVM names the LLVM sharp/llvm/build
# installs, where it stands in another checkout.
here="$(git rev-parse --show-toplevel)/sharp"
export CARGO_TARGET_DIR="$here/build/fuzz" RUSTFLAGS="--cfg tokio_unstable" MACOSX_DEPLOYMENT_TARGET=12.0
export LLVM_SYS_231_PREFIX="${SHARP_FUZZ_LLVM:-$here/build/$(uname -s | tr '[:upper:]' '[:lower:]')-$(uname -m)-llvm/install}"
# The interpreter links the SQLite of an engine's build, SHARP_FUZZ_ENGINE, whose php is what the fuzzers compare with.
export SHARP_FUZZ_ENGINE="${SHARP_FUZZ_ENGINE:-$here/build/$(uname -s | tr '[:upper:]' '[:lower:]')-$(uname -m)-engine}"
sqlite="$("$here/bin/engine-sqlite" "$SHARP_FUZZ_ENGINE/install")"
export SQLITE3_LIB_DIR="$sqlite/lib" SQLITE3_INCLUDE_DIR="$sqlite/include"

// lld's three drivers, ld64 for macOS, ld.lld for Linux and wasm-ld for the browser, run in this process.
#include "lld/Common/Driver.h"
#include "llvm/Support/raw_ostream.h"

LLD_HAS_DRIVER(elf)
LLD_HAS_DRIVER(macho)
LLD_HAS_DRIVER(wasm)

extern "C" int sharp_lld(const char *const *arguments, size_t count) {
  llvm::ArrayRef<const char *> args(const_cast<const char **>(arguments), count);
  return lld::lldMain(args, llvm::outs(), llvm::errs(),
                      {{lld::Gnu, &lld::elf::link}, {lld::Darwin, &lld::macho::link}, {lld::Wasm, &lld::wasm::link}})
      .retCode;
}

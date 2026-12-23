// lld's two drivers, ld64 for macOS and ld.lld for Linux, run in this process.
#include "lld/Common/Driver.h"
#include "llvm/Support/raw_ostream.h"

LLD_HAS_DRIVER(elf)
LLD_HAS_DRIVER(macho)

extern "C" int sharp_lld(const char *const *arguments, size_t count) {
  llvm::ArrayRef<const char *> args(const_cast<const char **>(arguments), count);
  return lld::lldMain(args, llvm::outs(), llvm::errs(),
                      {{lld::Gnu, &lld::elf::link}, {lld::Darwin, &lld::macho::link}})
      .retCode;
}

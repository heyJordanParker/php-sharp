// LLVM's split of a module into parts that compile apart, which its C API lacks.
#include "llvm/ADT/SmallVector.h"
#include "llvm/Bitcode/BitcodeWriter.h"
#include "llvm/IR/Module.h"
#include "llvm/Support/raw_ostream.h"
#include "llvm/Transforms/Utils/SplitModule.h"

// Gives `take` the bitcode of each of the parts, in order. The module is left with no local symbol.
extern "C" void sharp_split(LLVMModuleRef module, unsigned parts, void *taken,
                            void (*take)(void *, const char *, size_t)) {
  llvm::SplitModule(
      *llvm::unwrap(module), parts,
      [&](std::unique_ptr<llvm::Module> part) {
        llvm::SmallVector<char, 0> bytes;
        llvm::raw_svector_ostream out(bytes);
        llvm::WriteBitcodeToFile(*part, out);
        take(taken, bytes.data(), bytes.size());
      },
      /*PreserveLocals=*/false, /*RoundRobin=*/true);
}

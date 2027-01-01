// Splits a module into units that compile on their own, and archives the objects they give.
#include "llvm/ADT/DenseMap.h"
#include "llvm/ADT/DenseSet.h"
#include "llvm/ADT/SmallVector.h"
#include "llvm/Bitcode/BitcodeReader.h"
#include "llvm/Bitcode/BitcodeWriter.h"
#include "llvm/IR/Constants.h"
#include "llvm/IR/GlobalVariable.h"
#include "llvm/IR/Instructions.h"
#include "llvm/IR/Module.h"
#include "llvm/Object/ArchiveWriter.h"
#include "llvm/Support/MemoryBuffer.h"
#include "llvm/Support/raw_ostream.h"

#include <cstdint>
#include <string>
#include <vector>

using namespace llvm;

namespace {

// The units of the functions that use `root`, one bit each, through the constants that hold it. A global whose
// initializer holds it counts as the unit it is in when `byGlobal`, and else as the functions that use it do.
uint64_t usersOf(const Value *root, const DenseMap<const GlobalValue *, unsigned> &home, bool byGlobal) {
  uint64_t found = 0;
  DenseSet<const Value *> seen;
  SmallVector<const Value *, 16> work{root};
  while (!work.empty()) {
    const Value *next = work.pop_back_val();
    for (const User *user : next->users()) {
      if (!seen.insert(user).second) {
        continue;
      }
      if (const auto *instruction = dyn_cast<Instruction>(user)) {
        auto at = home.find(instruction->getFunction());
        if (at != home.end()) {
          found |= uint64_t(1) << at->second;
        }
      } else if (const auto *global = dyn_cast<GlobalValue>(user)) {
        if (!byGlobal) {
          work.push_back(global);
          continue;
        }
        auto at = home.find(global);
        if (at != home.end()) {
          found |= uint64_t(1) << at->second;
        }
      } else {
        work.push_back(user);
      }
    }
  }
  return found;
}

bool isDefinition(const GlobalValue &value) {
  if (const auto *variable = dyn_cast<GlobalVariable>(&value)) {
    return variable->hasInitializer();
  }
  return !value.isDeclaration();
}

} // namespace

// How a module splits: the bitcode of the whole of it, and the unit of each of its functions and globals, in the order
// the module holds them, which its bitcode keeps.
struct Split {
  SmallVector<char, 0> bitcode;
  std::vector<uint8_t> functions;
  std::vector<uint8_t> globals;
  size_t units;
};

// The unit of a declaration, and of the one global another module defines, which is a declaration in every unit.
constexpr uint8_t Nowhere = 0xff;
constexpr uint8_t Outside = 0xfe;

// Splits the module into as many units as there are `least` instructions in it, and `most` at the most. A unit holds
// the definitions of its functions, and of the globals that its functions use first. The one global named `outside`,
// which another module defines, is a declaration in each. Gives null when it can't: when the module holds an alias.
extern "C" Split *sharp_split(LLVMModuleRef source, size_t most, size_t least, const char *outside, size_t *count) {
  Module &module = *unwrap(source);
  if (most == 0 || most > 64 || least == 0 || !module.alias_empty() || !module.ifunc_empty()) {
    return nullptr;
  }
  StringRef except(outside);

  DenseMap<const GlobalValue *, unsigned> home;
  uint64_t total = 0;
  for (const Function &function : module) {
    if (!function.isDeclaration()) {
      total += function.getInstructionCount() + 1;
    }
  }
  size_t units = std::max<uint64_t>(1, std::min<uint64_t>(most, total / least));
  uint64_t before = 0;
  for (const Function &function : module) {
    if (function.isDeclaration()) {
      continue;
    }
    uint64_t weight = function.getInstructionCount() + 1;
    home[&function] = unsigned(std::min<uint64_t>(units - 1, (before + weight / 2) * units / total));
    before += weight;
  }
  for (const GlobalVariable &variable : module.globals()) {
    if (!isDefinition(variable) || variable.getName() == except) {
      continue;
    }
    uint64_t found = usersOf(&variable, home, false);
    home[&variable] = found == 0 ? 0 : unsigned(__builtin_ctzll(found));
  }

  // What another unit uses is a symbol every unit sees. The rest stays local to its unit.
  unsigned unnamed = 0;
  auto promote = [&](GlobalValue &value) {
    auto at = home.find(&value);
    if (at == home.end()) {
      return;
    }
    uint64_t found = usersOf(&value, home, true);
    if ((found & ~(uint64_t(1) << at->second)) == 0 || !value.hasLocalLinkage()) {
      return;
    }
    if (!value.hasName()) {
      value.setName("sharp.unit." + std::to_string(unnamed++));
    }
    value.setLinkage(GlobalValue::ExternalLinkage);
    value.setVisibility(GlobalValue::HiddenVisibility);
    value.setDSOLocal(true);
  };
  for (Function &function : module) {
    promote(function);
  }
  for (GlobalVariable &variable : module.globals()) {
    promote(variable);
  }

  auto *split = new Split();
  split->units = units;
  auto unit = [&](const GlobalValue &value) {
    auto at = home.find(&value);
    return at == home.end() ? Nowhere : uint8_t(at->second);
  };
  for (const Function &function : module) {
    split->functions.push_back(unit(function));
  }
  for (const GlobalVariable &variable : module.globals()) {
    split->globals.push_back(variable.getName() == except ? Outside : unit(variable));
  }
  raw_svector_ostream stream(split->bitcode);
  WriteBitcodeToFile(module, stream);
  *count = units;
  return split;
}

// Reads `unit` of the split into `into`: the code of its functions alone, which the bitcode of every other function is
// passed over for. Several threads read one split at once, each into a context of its own. Gives null when the
// bitcode can't be read.
extern "C" LLVMModuleRef sharp_split_unit(const Split *split, size_t unit, LLVMContextRef into) {
  MemoryBufferRef bytes(StringRef(split->bitcode.data(), split->bitcode.size()), "unit");
  Expected<std::unique_ptr<Module>> read = getLazyBitcodeModule(bytes, *unwrap(into));
  if (!read) {
    errs() << "could not read a unit: " << toString(read.takeError()) << "\n";
    return nullptr;
  }
  std::unique_ptr<Module> part = std::move(*read);
  size_t at = 0;
  for (Function &function : *part) {
    uint8_t home = split->functions[at++];
    if (home != Nowhere && home != unit) {
      function.deleteBody();
      function.setComdat(nullptr);
    }
  }
  at = 0;
  for (GlobalVariable &variable : part->globals()) {
    uint8_t home = split->globals[at++];
    if (home != Nowhere && home != unit) {
      variable.setInitializer(nullptr);
      variable.setLinkage(GlobalValue::ExternalLinkage);
      variable.setComdat(nullptr);
      variable.clearMetadata();
    }
  }
  if (Error failed = part->materializeAll()) {
    errs() << "could not read a unit's code: " << toString(std::move(failed)) << "\n";
    return nullptr;
  }
  // What the unit declares and never uses is left out.
  for (GlobalVariable &variable : make_early_inc_range(part->globals())) {
    if (variable.isDeclaration() && variable.use_empty()) {
      variable.eraseFromParent();
    }
  }
  for (Function &function : make_early_inc_range(*part)) {
    if (function.isDeclaration() && function.use_empty() && !function.isIntrinsic()) {
      function.eraseFromParent();
    }
  }
  return wrap(part.release());
}

extern "C" void sharp_split_free(Split *split) { delete split; }

// Writes the archive at `path` of the objects, each as its name, its bytes and its length. Returns 0, or 1 when it
// can't.
extern "C" int sharp_archive(const char *path, const char *const *names, const char *const *bytes,
                             const size_t *lengths, size_t count, int darwin) {
  std::vector<NewArchiveMember> members;
  for (size_t at = 0; at < count; at++) {
    members.push_back(NewArchiveMember(MemoryBufferRef(StringRef(bytes[at], lengths[at]), names[at])));
  }
  Error failed = writeArchive(path, members, SymtabWritingMode::NormalSymtab,
                              darwin ? object::Archive::K_DARWIN64 : object::Archive::K_GNU, true, false);
  if (failed) {
    errs() << "could not write " << path << ": " << toString(std::move(failed)) << "\n";
    return 1;
  }
  return 0;
}

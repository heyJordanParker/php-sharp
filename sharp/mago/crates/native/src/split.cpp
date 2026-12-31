// Splits a module into units that compile on their own, and archives the objects they give.
#include "llvm-c/Core.h"
#include "llvm/ADT/DenseMap.h"
#include "llvm/ADT/DenseSet.h"
#include "llvm/ADT/SmallVector.h"
#include "llvm/Bitcode/BitcodeReader.h"
#include "llvm/Bitcode/BitcodeWriter.h"
#include "llvm/IR/Constants.h"
#include "llvm/IR/GlobalVariable.h"
#include "llvm/IR/Instructions.h"
#include "llvm/IR/LLVMContext.h"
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

// Writes the bitcode of the module once to `ready`, with the unit each function and each global belongs to, and gives
// how many units there are: as many as there are `least` instructions in the module, and `most` at the most. A unit
// holds the definitions of its functions, and of the globals that its functions use first, and `sharp_load` reads it.
// The one global named `outside`, which another module defines, is a declaration in each. Gives 0 when it can't: when
// the module holds an alias.
extern "C" size_t sharp_split(LLVMModuleRef source, size_t most, size_t least, const char *outside,
                              void (*ready)(void *, size_t, const char *, size_t, const uint32_t *, size_t),
                              void *user) {
  Module &module = *unwrap(source);
  if (most == 0 || most > 64 || least == 0 || !module.alias_empty() || !module.ifunc_empty()) {
    return 0;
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

  // The unit of each function in the module's order, then of each global. A declaration has none.
  std::vector<uint32_t> homes;
  for (const Function &function : module) {
    auto at = home.find(&function);
    homes.push_back(at == home.end() ? UINT32_MAX : at->second);
  }
  for (const GlobalVariable &variable : module.globals()) {
    auto at = home.find(&variable);
    homes.push_back(at == home.end() ? UINT32_MAX : at->second);
  }
  SmallVector<char, 0> bytes;
  raw_svector_ostream stream(bytes);
  WriteBitcodeToFile(module, stream);
  ready(user, units, bytes.data(), bytes.size(), homes.data(), homes.size());
  return units;
}

// Reads the unit `unit` of the module `sharp_split` wrote: only the functions of the unit are read, and what the unit
// declares and never uses is left out, with the information of the code it would name. Gives null and a message in
// `failed` when the bitcode can't be read.
extern "C" LLVMModuleRef sharp_load(LLVMContextRef context, const char *bytes, size_t length, const uint32_t *homes,
                                    size_t count, size_t unit, char **failed) {
  Expected<std::unique_ptr<Module>> loaded =
      getLazyBitcodeModule(MemoryBufferRef(StringRef(bytes, length), "unit"), *unwrap(context), true);
  if (!loaded) {
    *failed = LLVMCreateMessage(toString(loaded.takeError()).c_str());
    return nullptr;
  }
  std::unique_ptr<Module> part = std::move(*loaded);
  size_t at = 0;
  for (Function &function : *part) {
    uint32_t owner = at < count ? homes[at] : UINT32_MAX;
    at++;
    if (function.isDeclaration()) {
      continue;
    }
    if (owner != unit) {
      function.deleteBody();
    } else if (Error error = function.materialize()) {
      *failed = LLVMCreateMessage(toString(std::move(error)).c_str());
      return nullptr;
    }
  }
  for (GlobalVariable &variable : part->globals()) {
    uint32_t owner = at < count ? homes[at] : UINT32_MAX;
    at++;
    if (variable.hasInitializer() && owner != unit) {
      variable.setInitializer(nullptr);
    }
  }
  for (Function &function : make_early_inc_range(*part)) {
    if (!function.isDeclaration()) {
      continue;
    }
    function.removeDeadConstantUsers();
    if (function.use_empty() && !function.isIntrinsic()) {
      function.eraseFromParent();
    } else {
      function.clearMetadata();
    }
  }
  for (GlobalVariable &variable : make_early_inc_range(part->globals())) {
    if (!variable.isDeclaration()) {
      continue;
    }
    variable.removeDeadConstantUsers();
    if (variable.use_empty()) {
      variable.eraseFromParent();
    } else {
      variable.clearMetadata();
    }
  }
  return wrap(part.release());
}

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

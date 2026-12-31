// Splits a module into units that compile on their own, and archives the objects they give.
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
#include <cstdio>
#include <ctime>
#include <cstdlib>
#include <cstring>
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

// The units of a module: which unit each of its functions and globals belongs to, and its bitcode, which each unit's
// thread reads on its own.
struct Plan {
  SmallVector<char, 0> bitcode;
  // The unit of each function and each global, in the order of the module, or `none` for what the module only
  // declares and `drop` for the one global another module defines.
  std::vector<uint8_t> functions;
  std::vector<uint8_t> globals;
  size_t units = 0;
};

constexpr uint8_t none = 255;
constexpr uint8_t drop = 254;

// Plans the units of the module: as many as there are `least` instructions in it, and `most` at the most. A unit holds
// the definitions of its functions, and of the globals that its functions use first. The one global named `outside`,
// which another module defines, is a declaration in each. Gives null when it can't: when the module holds an alias.
extern "C" Plan *sharp_plan(LLVMModuleRef source, size_t most, size_t least, const char *outside) {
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

  auto *plan = new Plan();
  plan->units = units;
  for (const Function &function : module) {
    auto at = home.find(&function);
    plan->functions.push_back(at == home.end() ? none : uint8_t(at->second));
  }
  for (const GlobalVariable &variable : module.globals()) {
    auto at = home.find(&variable);
    plan->globals.push_back(at != home.end() ? uint8_t(at->second)
                            : variable.hasInitializer() ? drop
                                                        : none);
  }
  raw_svector_ostream stream(plan->bitcode);
  WriteBitcodeToFile(module, stream);
  return plan;
}

extern "C" size_t sharp_plan_units(const Plan *plan) { return plan->units; }

extern "C" void sharp_plan_free(Plan *plan) { delete plan; }

// Writes the bitcode of one unit into a buffer that `sharp_unit_free` frees, and gives 0, or 1 when it can't. The
// unit is read from the module's bitcode in a context of its own, with no other unit's function bodies, so each unit
// can be cut by a thread of its own.
static double cpu() {
  timespec at;
  clock_gettime(CLOCK_THREAD_CPUTIME_ID, &at);
  return double(at.tv_sec) + double(at.tv_nsec) / 1e9;
}

extern "C" int sharp_unit(const Plan *plan, size_t unit, char **bytes, size_t *length) {
  double t0 = cpu();
  LLVMContext context;
  MemoryBufferRef buffer(StringRef(plan->bitcode.data(), plan->bitcode.size()), "module");
  Expected<std::unique_ptr<Module>> read = getLazyBitcodeModule(buffer, context);
  if (!read) {
    consumeError(read.takeError());
    return 1;
  }
  Module &part = **read;
  double t1 = cpu();
  size_t at = 0;
  for (Function &function : part) {
    uint8_t home = plan->functions[at++];
    if (home == none || home == unit) {
      continue;
    }
    function.setPersonalityFn(nullptr);
    function.deleteBody();
    function.setComdat(nullptr);
  }
  at = 0;
  for (GlobalVariable &variable : part.globals()) {
    uint8_t home = plan->globals[at++];
    if (home == none || home == unit) {
      continue;
    }
    variable.setInitializer(nullptr);
    variable.setLinkage(GlobalValue::ExternalLinkage);
    variable.setComdat(nullptr);
  }
  double t2 = cpu();
  if (Error failed = part.materializeAll()) {
    consumeError(std::move(failed));
    return 1;
  }
  double t3 = cpu();
  // What the unit declares and never uses is left out, with the information of the code it would name.
  for (Function &function : make_early_inc_range(part)) {
    if (!function.isDeclaration()) {
      continue;
    }
    if (function.use_empty() && !function.isIntrinsic()) {
      function.eraseFromParent();
    } else {
      function.clearMetadata();
    }
  }
  for (GlobalVariable &variable : make_early_inc_range(part.globals())) {
    if (!variable.isDeclaration()) {
      continue;
    }
    if (variable.use_empty()) {
      variable.eraseFromParent();
    } else {
      variable.clearMetadata();
    }
  }
  double t4 = cpu();
  SmallVector<char, 0> written;
  raw_svector_ostream stream(written);
  WriteBitcodeToFile(part, stream);
  double t5 = cpu();
  fprintf(stderr, "CUT %zu parse=%.2f strip=%.2f materialize=%.2f erase=%.2f write=%.2f total=%.2f\n", unit, t1 - t0, t2 - t1, t3 - t2, t4 - t3, t5 - t4, t5 - t0);
  *bytes = static_cast<char *>(malloc(written.size()));
  memcpy(*bytes, written.data(), written.size());
  *length = written.size();
  return 0;
}

extern "C" void sharp_unit_free(char *bytes) { free(bytes); }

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

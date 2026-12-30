// The runtime's bitcode. A release of the runtime is split once: into an object that holds all of it, and into the
// functions small enough to stand in the code that calls them. A program's module takes those in before LLVM optimizes
// it, as ThinLTO imports them, so a call of the runtime costs what a call of the program's own code does.
#include "llvm-c/Core.h"
#include "llvm-c/TargetMachine.h"
#include "llvm/Bitcode/BitcodeReader.h"
#include "llvm/Bitcode/BitcodeWriter.h"
#include "llvm/IR/LLVMContext.h"
#include "llvm/IR/LegacyPassManager.h"
#include "llvm/IR/Module.h"
#include "llvm/IR/Verifier.h"
#include "llvm/Linker/IRMover.h"
#include "llvm/MC/TargetRegistry.h"
#include "llvm/Support/FileSystem.h"
#include "llvm/Support/MemoryBuffer.h"
#include "llvm/Support/raw_ostream.h"
#include "llvm/Target/TargetMachine.h"
#include "llvm/Target/TargetOptions.h"
#include "llvm/TargetParser/Triple.h"
#include "llvm/Transforms/Utils/Cloning.h"

using namespace llvm;

namespace {

// The most instructions a function a program takes in has. The inliner decides about each call of it.
constexpr unsigned Largest = 400;

char *refuse(const Twine &why) { return LLVMCreateMessage(why.str().c_str()); }

// Gives every name of the module's own another module can say, so code of the runtime means the same in a program.
void share(Module &module) {
  unsigned unnamed = 0;
  auto promote = [&](GlobalValue &value) {
    if (!value.hasLocalLinkage())
      return;
    value.setName("sharp.rt." + (value.hasName() ? value.getName() : StringRef(std::to_string(unnamed++))));
    value.setLinkage(GlobalValue::ExternalLinkage);
    value.setVisibility(GlobalValue::HiddenVisibility);
    if (auto *object = dyn_cast<GlobalObject>(&value))
      object->setComdat(nullptr);
  };
  for (Function &function : module)
    promote(function);
  for (GlobalVariable &variable : module.globals())
    promote(variable);
  for (GlobalAlias &alias : module.aliases())
    promote(alias);
}

// Whether a program's code takes a copy of the function in.
bool taken(const Function &function) {
  return !function.isDeclaration() && !function.isInterposable() && !function.hasFnAttribute(Attribute::NoInline) &&
         !function.hasFnAttribute(Attribute::Cold) && function.getInstructionCount() <= Largest;
}

// Whether a program's code reads the value of the constant itself.
bool taken(const GlobalVariable &variable) {
  return variable.isConstant() && variable.hasDefinitiveInitializer() && !variable.isThreadLocal() &&
         variable.getDataLayout().getTypeAllocSize(variable.getValueType()) <= 256;
}

std::error_code writeModule(const Module &module, const char *path) {
  std::error_code failed;
  raw_fd_ostream file(path, failed, sys::fs::OF_None);
  if (!failed)
    WriteBitcodeToFile(module, file);
  return failed;
}

} // namespace

// Splits the bitcode at `path` into the object at `object`, which holds all of it, and the bitcode at `inlined`, which
// holds what programs take in. It gives null, or a message LLVMDisposeMessage frees.
extern "C" char *sharp_split_runtime(LLVMTargetMachineRef machine, const char *path, const char *object,
                                     const char *inlined) {
  auto &target = *reinterpret_cast<TargetMachine *>(machine);
  target.Options.FunctionSections = true;
  target.Options.DataSections = true;
  LLVMContext context;
  auto file = MemoryBuffer::getFile(path);
  if (!file)
    return refuse(Twine(path) + ": " + file.getError().message());
  auto read = parseBitcodeFile((*file)->getMemBufferRef(), context);
  if (!read)
    return refuse(Twine(path) + ": " + toString(read.takeError()));
  Module &module = **read;
  module.setTargetTriple(target.getTargetTriple());
  module.setDataLayout(target.createDataLayout());
  share(module);

  std::error_code failed;
  {
    // The code generator changes the module, so it writes a copy.
    auto copy = CloneModule(module);
    raw_fd_ostream out(object, failed, sys::fs::OF_None);
    if (failed)
      return refuse(Twine(object) + ": " + failed.message());
    legacy::PassManager passes;
    if (target.addPassesToEmitFile(passes, out, nullptr, CodeGenFileType::ObjectFile))
      return refuse("LLVM writes no object for this machine");
    passes.run(*copy);
  }

  for (const char *list : {"llvm.used", "llvm.compiler.used", "llvm.global_ctors", "llvm.global_dtors"})
    if (GlobalVariable *held = module.getGlobalVariable(list))
      held->eraseFromParent();
  // A program calls what an alias names under the alias's own name, whose definition only the object holds.
  for (GlobalAlias &alias : make_early_inc_range(module.aliases())) {
    auto *named = dyn_cast<Function>(alias.getAliaseeObject());
    std::string name = alias.getName().str();
    alias.replaceAllUsesWith(alias.getAliasee());
    alias.eraseFromParent();
    if (named)
      Function::Create(named->getFunctionType(), GlobalValue::ExternalLinkage, name, module)->copyAttributesFrom(named);
  }
  for (Function &function : module) {
    if (function.isDeclaration())
      continue;
    if (taken(function))
      function.setLinkage(GlobalValue::AvailableExternallyLinkage);
    else
      function.deleteBody();
    function.setComdat(nullptr);
  }
  for (GlobalVariable &variable : module.globals()) {
    if (variable.isDeclaration())
      continue;
    if (taken(variable)) {
      variable.setLinkage(GlobalValue::AvailableExternallyLinkage);
    } else {
      variable.setInitializer(nullptr);
      variable.setLinkage(GlobalValue::ExternalLinkage);
    }
    variable.setComdat(nullptr);
  }
  while (true) {
    SmallVector<GlobalValue *> unread;
    for (GlobalValue &value : module.global_values())
      if (value.isDeclaration() && value.use_empty())
        unread.push_back(&value);
    if (unread.empty())
      break;
    for (GlobalValue *value : unread)
      value->eraseFromParent();
  }
  if (std::string why; true) {
    raw_string_ostream said(why);
    if (verifyModule(module, &said))
      return refuse(why);
  }
  if ((failed = writeModule(module, inlined)))
    return refuse(Twine(inlined) + ": " + failed.message());
  return nullptr;
}

// Takes what `program` calls of the bitcode at `path` into it, as copies LLVM drops once it inlined them. It gives null,
// or a message LLVMDisposeMessage frees.
extern "C" char *sharp_take_runtime(LLVMModuleRef program, const char *path) {
  Module &module = *unwrap(program);
  auto file = MemoryBuffer::getFile(path);
  if (!file)
    return refuse(Twine(path) + ": " + file.getError().message());
  auto runtime = getOwningLazyBitcodeModule(std::move(*file), module.getContext());
  if (!runtime)
    return refuse(Twine(path) + ": " + toString(runtime.takeError()));
  (*runtime)->setTargetTriple(module.getTargetTriple());
  (*runtime)->setDataLayout(module.getDataLayout());
  SmallVector<GlobalValue *> called;
  for (const Function &declared : module) {
    Function *defined = declared.isDeclaration() ? (*runtime)->getFunction(declared.getName()) : nullptr;
    if (!defined)
      continue;
    // A call whose types differ from the function's is undefined, and LLVM would delete it.
    if (defined->getFunctionType() != declared.getFunctionType())
      return refuse(Twine("the program and the runtime disagree on the types of ") + declared.getName());
    if (!defined->isDeclaration())
      called.push_back(defined);
  }
  auto reached = [](GlobalValue &value, IRMover::ValueAdder add) {
    if (!value.isDeclaration())
      add(value);
  };
  if (Error failed = IRMover(module).move(std::move(*runtime), called, reached, /*IsPerformingImport=*/true))
    return refuse(Twine(path) + ": " + toString(std::move(failed)));
  return nullptr;
}

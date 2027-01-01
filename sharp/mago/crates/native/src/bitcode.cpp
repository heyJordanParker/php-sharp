// The runtime's bitcode. A release of the runtime is split once: into an object that holds all of it, and into the
// functions small enough to stand in the code that calls them. A program's module takes those in before LLVM optimizes
// it, as ThinLTO imports them, so a call of the runtime costs what a call of the program's own code does.
#include "llvm-c/Core.h"
#include "llvm-c/TargetMachine.h"
#include "loops.h"

#include "llvm/Bitcode/BitcodeReader.h"
#include "llvm/Bitcode/BitcodeWriter.h"
#include "llvm/IR/IRBuilder.h"
#include "llvm/IR/LLVMContext.h"
#include "llvm/IR/LegacyPassManager.h"
#include "llvm/IR/InstIterator.h"
#include "llvm/IR/Module.h"
#include "llvm/IR/Verifier.h"
#include "llvm/Linker/IRMover.h"
#include "llvm/MC/MCAsmInfo.h"
#include "llvm/MC/TargetRegistry.h"
#include "llvm/Support/CommandLine.h"
#include "llvm/Support/FileSystem.h"
#include "llvm/Support/MemoryBuffer.h"
#include "llvm/Support/raw_ostream.h"
#include "llvm/Passes/PassBuilder.h"
#include "llvm/Target/TargetMachine.h"
#include "llvm/Target/TargetOptions.h"
#include "llvm/TargetParser/Triple.h"
#include "llvm/Transforms/IPO/AlwaysInliner.h"
#include "llvm/Transforms/IPO/ElimAvailExtern.h"
#include "llvm/Transforms/IPO/FunctionAttrs.h"
#include "llvm/Transforms/IPO/GlobalDCE.h"
#include "llvm/Transforms/InstCombine/InstCombine.h"
#include "llvm/Transforms/Scalar/ConstraintElimination.h"
#include "llvm/Transforms/Scalar/CorrelatedValuePropagation.h"
#include "llvm/Transforms/Scalar/EarlyCSE.h"
#include "llvm/Transforms/Scalar/GVN.h"
#include "llvm/Transforms/Scalar/JumpThreading.h"
#include "llvm/Transforms/Scalar/LoopIdiomRecognize.h"
#include "llvm/Transforms/Scalar/LoopPassManager.h"
#include "llvm/Transforms/Scalar/SROA.h"
#include "llvm/Transforms/Scalar/SimplifyCFG.h"
#include "llvm/Transforms/Utils/Cloning.h"
#include "llvm/Transforms/Utils/Local.h"
#include "llvm/Transforms/Utils/SplitModule.h"

#include <thread>

using namespace llvm;

namespace {

// The most instructions a function a program takes in has. The inliner decides about each call of it.
constexpr unsigned Largest = 400;

// The functions that give and take back memory. LLVM drops an object no code reads as long as it sees both as calls, so
// their code is taken in once all else is optimized, in a program as in the runtime itself.
constexpr StringLiteral Allocate = "sharp_allocate", Free = "sharp_free";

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

// The functions of the runtime that take a function of the program, and call it in a loop.
bool asks(const Function &function) {
  return function.getName().starts_with("sharp_list_sorted_with_") || function.getName() == "sharp_packed_find_fields";
}

// Whether a program's code takes a copy of the function in.
bool taken(const Function &function) {
  if (asks(function))
    return !function.isDeclaration();
  return !function.isDeclaration() && !function.isInterposable() && !function.hasFnAttribute(Attribute::NoInline) &&
         !function.hasFnAttribute(Attribute::Cold) && function.getInstructionCount() <= Largest;
}

// Whether a program's code reads the value of the constant itself.
bool taken(const GlobalVariable &variable) {
  return variable.isConstant() && variable.hasDefinitiveInitializer() && !variable.isThreadLocal() &&
         variable.getDataLayout().getTypeAllocSize(variable.getValueType()) <= 256;
}

// Whether the function goes on after what a call of it throws.
bool catches(const Function &function) {
  for (const BasicBlock &block : function)
    if (const LandingPadInst *lands = block.getLandingPadInst())
      for (unsigned at = 0; at < lands->getNumClauses(); at++)
        if (lands->isCatch(at))
          return true;
  return false;
}

// Leaves out what a function does when a call in it panics. No panic leaves the runtime: it ends the program, and has
// said so before it unwinds, so a program's copy of the function has nothing to clean up.
void endAtPanics(Function &function) {
  for (BasicBlock &block : make_early_inc_range(function))
    if (auto *invoke = dyn_cast<InvokeInst>(block.getTerminator()))
      changeToCall(invoke);
  removeUnreachableBlocks(function);
  function.setPersonalityFn(nullptr);
  function.setDoesNotThrow();
}

// Gives the function a body that is the one instruction `last` writes.
void rewrite(Function &function, function_ref<void(IRBuilder<> &)> last) {
  function.deleteBody();
  function.setPersonalityFn(nullptr);
  IRBuilder<> builder(BasicBlock::Create(function.getContext(), "", &function));
  last(builder);
}

// The function of Rust's own library whose mangled name holds `part`.
Function *ofRust(Module &module, StringRef part) {
  for (Function &function : module)
    if (!function.isDeclaration() && function.getName().contains(part))
      return &function;
  return nullptr;
}

// Leaves out the calls Rust lists where a panic sets RUST_BACKTRACE, whose reader of debug information is the largest
// part of a small program, and a program has none for it to read. The panic still says its message and its line.
bool listNoCalls(Module &module) {
  Function *lists = ofRust(module, "16DisplayBacktrace");
  if (lists)
    rewrite(*lists, [&](IRBuilder<> &builder) { builder.CreateRet(Constant::getNullValue(lists->getReturnType())); });
  return lists;
}

// Has a panic end the program where it stands, so no function says what it does as one goes through it.
bool endAllAtPanics(Module &module) {
  Function *starts = ofRust(module, "18___rust_start_panic");
  if (!starts)
    return false;
  rewrite(*starts, [&](IRBuilder<> &builder) {
    builder.CreateCall(module.getOrInsertFunction("abort", builder.getVoidTy()));
    builder.CreateUnreachable();
  });
  // The runtime says what panicked without the hooks and the names of threads that Rust's own library asks for.
  Function *says = module.getFunction("sharp_panicked"), *begins = ofRust(module, "17rust_begin_unwind");
  if (!says || !begins)
    return false;
  rewrite(*begins, [&](IRBuilder<> &builder) {
    builder.CreateCall(says, begins->getArg(0));
    builder.CreateUnreachable();
  });
  for (Function &function : module) {
    function.removeFnAttr(Attribute::UWTable);
    if (!function.isDeclaration())
      endAtPanics(function);
    else if (!function.isIntrinsic())
      function.setDoesNotThrow();
  }
  module.setUwtable(UWTableKind::None);
  return true;
}

std::error_code writeModule(const Module &module, const char *path) {
  std::error_code failed;
  raw_fd_ostream file(path, failed, sys::fs::OF_None);
  if (!failed)
    WriteBitcodeToFile(module, file);
  return failed;
}

void describeMemory(Module &module) {
  LLVMContext &context = module.getContext();
  // LLVM takes a read of the word of a text, which threads share, to write anything.
  if (Function *reads = module.getFunction("sharp_text_same_apart")) {
    reads->setMemoryEffects(MemoryEffects::readOnly());
    reads->setWillReturn();
  }
  // C says what these do, and the ones Rust brings along could be replaced by any others.
  for (StringRef name : {"bcmp", "memcmp", "strlen"})
    if (Function *reads = module.getFunction(name)) {
      reads->setMemoryEffects(MemoryEffects::argMemOnly(ModRefInfo::Ref));
      reads->setWillReturn();
      reads->setDoesNotThrow();
      reads->setDoesNotFreeMemory();
      reads->setNoSync();
    }
  // What a program holds stays as it is while a line is written.
  for (StringRef name : {"sharp_console_begin_line", "sharp_console_write", "sharp_console_write_int", "sharp_console_end_line"})
    if (Function *writes = module.getFunction(name)) {
      writes->setMemoryEffects(MemoryEffects::argMemOnly(ModRefInfo::Ref) | MemoryEffects::inaccessibleMemOnly());
      for (Argument &argument : writes->args())
        if (argument.getType()->isPointerTy())
          argument.addAttr(Attribute::getWithCaptureInfo(context, CaptureInfo::none()));
    }
  // The exception that a failed check makes is a new object, which no code held before.
  Function *makes = module.getFunction("exception.new");
  if (makes && none_of(instructions(makes), [&](Instruction &instruction) {
        auto *call = dyn_cast<CallBase>(&instruction);
        return call && !call->getCalledFunction()->getName().starts_with(Allocate);
      })) {
    makes->setMemoryEffects(MemoryEffects::argMemOnly(ModRefInfo::Ref) | MemoryEffects::inaccessibleMemOnly());
    makes->addRetAttr(Attribute::NoAlias);
    makes->addRetAttr(Attribute::NonNull);
  }
  auto kind = [&](AllocFnKind kind) { return Attribute::get(context, Attribute::AllocKind, uint64_t(kind)); };
  if (Function *allocate = module.getFunction(Allocate)) {
    allocate->addFnAttr(kind(AllocFnKind::Alloc | AllocFnKind::Uninitialized));
    allocate->addFnAttr(Attribute::getWithAllocSizeArgs(context, 0, std::nullopt));
    allocate->addFnAttr("alloc-family", "sharp");
    allocate->setMemoryEffects(MemoryEffects::inaccessibleMemOnly());
    allocate->addRetAttr(Attribute::NoAlias);
    allocate->addRetAttr(Attribute::NonNull);
    allocate->addRetAttr(Attribute::getWithAlignment(context, Align(8)));
    allocate->setWillReturn();
    allocate->setDoesNotThrow();
  }
  // A list that holds nothing yet is one that only its holder knows, whose elements no code reaches but through it.
  for (Function &function : module)
    if (function.getName().starts_with("sharp_list_roomy_")) {
      function.addRetAttr(Attribute::NoAlias);
      function.addRetAttr(Attribute::NonNull);
      function.addRetAttr(Attribute::getWithDereferenceableBytes(context, ListSize));
      function.addRetAttr(Attribute::getWithAlignment(context, Align(8)));
      function.setWillReturn();
    }
  if (Function *free = module.getFunction(Free)) {
    free->addFnAttr(kind(AllocFnKind::Free));
    free->addFnAttr("alloc-family", "sharp");
    free->setMemoryEffects(MemoryEffects::inaccessibleOrArgMemOnly());
    free->addParamAttr(0, Attribute::AllocatedPointer);
    free->addParamAttr(0, Attribute::getWithCaptureInfo(context, CaptureInfo::none()));
    free->setWillReturn();
    free->setDoesNotThrow();
  }
}

void run(TargetMachine &target, Module &module, const PipelineTuningOptions &tuning,
         function_ref<ModulePassManager(PassBuilder &)> passes) {
  LoopAnalysisManager loops;
  FunctionAnalysisManager functions;
  CGSCCAnalysisManager components;
  ModuleAnalysisManager modules;
  // No thread sees another's object change: one that several hold has a copy made before a write. So a loop may keep what
  // it writes to a new object in a register.
  const ThreadModel::Model threads = std::exchange(target.Options.ThreadModel, ThreadModel::Single);
  PassBuilder builder(&target, tuning);
  builder.registerModuleAnalyses(modules);
  builder.registerCGSCCAnalyses(components);
  builder.registerFunctionAnalyses(functions);
  builder.registerLoopAnalyses(loops);
  builder.crossRegisterProxies(loops, functions, components, modules);
  passes(builder).run(module, modules);
  target.Options.ThreadModel = threads;
}

// Writes the code that gives and takes back memory into each function that calls it.
ModulePassManager takeMemoryIn(Module &module) {
  for (StringRef name : {Allocate, Free})
    if (Function *function = module.getFunction(name))
      function->addFnAttr(Attribute::AlwaysInline);
  // The lists of free memory are ones that the code around a call reaches from here on, and not the runtime alone.
  for (Function &function : module) {
    MemoryEffects effects = function.getMemoryEffects();
    if (!function.isIntrinsic())
      function.setMemoryEffects(effects.getWithModRef(IRMemLocation::Other, effects.getModRef(IRMemLocation::Other) |
                                                                               effects.getModRef(IRMemLocation::InaccessibleMem)));
  }
  ModulePassManager passes;
  passes.addPass(AlwaysInlinerPass(/*InsertLifetimeIntrinsics=*/false));
  FunctionPassManager cleans;
  cleans.addPass(EarlyCSEPass(/*UseMemorySSA=*/true));
  cleans.addPass(InstCombinePass());
  // The code around a call often says how large the memory is at most.
  cleans.addPass(CorrelatedValuePropagationPass());
  cleans.addPass(SimplifyCFGPass());
  passes.addPass(createModuleToFunctionPassAdaptor(std::move(cleans)));
  return passes;
}

// How many objects each runtime is written as, each by a thread of its own.
constexpr unsigned Objects = 12;

// Writes the module as the objects `name`.0.o and on, and gives why it can't, or nothing.
std::string writeObjects(const TargetMachine &target, Module &module, const std::string &name) {
  std::vector<SmallVector<char, 0>> parts;
  SplitModule(module, Objects, [&](std::unique_ptr<Module> part) {
    raw_svector_ostream written(parts.emplace_back());
    WriteBitcodeToFile(*part, written);
  });
  std::vector<std::string> refused(parts.size());
  auto write = [&](size_t at) {
    std::string path = name + "." + std::to_string(at) + ".o";
    LLVMContext context;
    auto part = parseBitcodeFile(MemoryBufferRef(StringRef(parts[at].data(), parts[at].size()), path), context);
    if (!part) {
      refused[at] = path + ": " + toString(part.takeError());
      return;
    }
    std::unique_ptr<TargetMachine> own(target.getTarget().createTargetMachine(
        target.getTargetTriple(), target.getTargetCPU(), target.getTargetFeatureString(), target.Options,
        target.getRelocationModel(), std::nullopt, target.getOptLevel()));
    // lld drops the table of what a function does as it unwinds with the function only where the two are tied together,
    // which GNU's assembler can't say before 2.36. LLVM writes the object itself.
    const_cast<MCAsmInfo &>(own->getMCAsmInfo()).setBinutilsVersion({2, 36});
    std::error_code failed;
    raw_fd_ostream out(path, failed, sys::fs::OF_None);
    legacy::PassManager passes;
    if (failed)
      refused[at] = path + ": " + failed.message();
    else if (own->addPassesToEmitFile(passes, out, nullptr, CodeGenFileType::ObjectFile))
      refused[at] = "LLVM writes no object for this machine";
    else
      passes.run(**part);
  };
  std::vector<std::thread> threads;
  for (size_t at = 0; at < parts.size(); at++)
    threads.emplace_back(write, at);
  for (std::thread &thread : threads)
    thread.join();
  for (const std::string &why : refused)
    if (!why.empty())
      return why;
  return "";
}

} // namespace

// Splits the bitcode at `path` into files of the folder `folder`: the objects `whole`, which hold all of it, those named
// `ending`, which hold all of it for a program no panic goes through, and the bitcode `inlined.bc`, which holds what
// programs take in. It gives null, or a message LLVMDisposeMessage frees.
extern "C" char *sharp_split_runtime(LLVMTargetMachineRef machine, const char *path, const char *folder) {
  auto &target = *reinterpret_cast<TargetMachine *>(machine);
  target.Options.FunctionSections = true;
  target.Options.DataSections = true;
  const std::string into = std::string(folder) + "/";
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
  for (StringRef name : {Allocate, Free})
    if (Function *function = module.getFunction(name))
      function->removeFnAttr(Attribute::NoInline);
  // On Linux the runtime is always part of the executable, where a thread's own memory is at a fixed place.
  if (target.getTargetTriple().isOSLinux())
    for (GlobalVariable &variable : module.globals())
      if (variable.isThreadLocal())
        variable.setThreadLocalMode(GlobalValue::LocalExecTLSModel);

  if (!listNoCalls(module))
    return refuse("Rust's library has no list of calls to leave out of a panic");
  for (const char *written : {"whole", "ending"}) {
    // The code generator changes the module, so it writes a copy.
    auto copy = CloneModule(module);
    if (written == StringRef("ending") && !endAllAtPanics(*copy))
      return refuse("Rust's library has no start of a panic to end the program at");
    run(target, *copy, PipelineTuningOptions(), [&](PassBuilder &) { return takeMemoryIn(*copy); });
    if (std::string why = writeObjects(target, *copy, into + written); !why.empty())
      return refuse(why);
  }

  for (const char *list : {"llvm.used", "llvm.compiler.used", "llvm.global_ctors", "llvm.global_dtors"})
    if (GlobalVariable *held = module.getGlobalVariable(list))
      held->eraseFromParent();
  // A program calls what an alias names under the alias's own name, so that one is a function of its own here.
  for (GlobalAlias &alias : make_early_inc_range(module.aliases())) {
    auto *named = dyn_cast<Function>(alias.getAliaseeObject());
    std::string name = alias.getName().str();
    alias.replaceAllUsesWith(alias.getAliasee());
    alias.eraseFromParent();
    if (named) {
      ValueToValueMapTy values;
      Function *copy = CloneFunction(named, values);
      copy->setName(name);
      copy->setLinkage(GlobalValue::ExternalLinkage);
    }
  }
  // What a function does with the memory it is given is worked out again now, for the calls of those whose code stays here.
  describeMemory(module);
  run(target, module, PipelineTuningOptions(), [](PassBuilder &) {
    ModulePassManager passes;
    passes.addPass(createModuleToPostOrderCGSCCPassAdaptor(PostOrderFunctionAttrsPass()));
    return passes;
  });
  for (Function &function : module) {
    if (function.isDeclaration())
      continue;
    bool goesOn = catches(function);
    if (!goesOn)
      endAtPanics(function);
    if (!goesOn && taken(function))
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
  const std::string inlined = into + "inlined.bc";
  if (std::error_code failed = writeModule(module, inlined.c_str()))
    return refuse(Twine(inlined) + ": " + failed.message());
  return nullptr;
}

namespace {

// Takes what the module calls of the runtime at `path` into it, as copies LLVM drops once it inlined them, but for the
// two functions of an object's memory, or those two alone.
Error take(Module &module, const char *path, bool memory) {
  auto file = MemoryBuffer::getFile(path);
  if (!file)
    return createStringError(file.getError(), path);
  auto runtime = getOwningLazyBitcodeModule(std::move(*file), module.getContext());
  if (!runtime)
    return runtime.takeError();
  (*runtime)->setTargetTriple(module.getTargetTriple());
  (*runtime)->setDataLayout(module.getDataLayout());
  auto wanted = [&](const GlobalValue &value) {
    return !value.isDeclaration() && (value.getName() == Allocate || value.getName() == Free) == memory;
  };
  SmallVector<GlobalValue *> called;
  for (Function &declared : module) {
    Function *defined = declared.isDeclaration() ? (*runtime)->getFunction(declared.getName()) : nullptr;
    if (!defined)
      continue;
    // The program names some functions with types that only pass the same registers. A call of those stays a call of
    // the runtime's object, because LLVM takes nothing in through a call of another type.
    if (defined->getFunctionType() == declared.getFunctionType() && wanted(*defined))
      called.push_back(defined);
  }
  auto reached = [&](GlobalValue &value, IRMover::ValueAdder add) {
    if (memory ? !value.isDeclaration() : wanted(value))
      add(value);
  };
  if (Error failed = IRMover(module).move(std::move(*runtime), called, reached, /*IsPerformingImport=*/true))
    return failed;
  return Error::success();
}

} // namespace

// Gives each call that names the program's function to one of the runtime's its own copy of that one, with the function
// written into it, so the loop calls it by name and LLVM can inline it.
static void askByName(Module &module) {
  SmallVector<std::pair<CallInst *, unsigned>> found;
  for (Function &function : module)
    if (asks(function) && !function.isDeclaration())
      for (User *user : function.users())
        if (auto *call = dyn_cast<CallInst>(user); call && call->getCalledFunction() == &function)
          for (unsigned at = 0; at < call->arg_size(); at++)
            if (isa<Function>(call->getArgOperand(at)))
              found.push_back({call, at});
  for (auto [call, at] : found) {
    ValueToValueMapTy values;
    Function *copy = CloneFunction(call->getCalledFunction(), values);
    copy->setLinkage(GlobalValue::InternalLinkage);
    copy->getArg(at)->replaceAllUsesWith(call->getArgOperand(at));
    call->setCalledFunction(copy);
  }
}

// Optimizes `program`, with the code it calls of the runtime's bitcode at `path`, or alone where `path` is null. It gives
// null, or a message LLVMDisposeMessage frees.
extern "C" char *sharp_optimize(LLVMTargetMachineRef machine, LLVMModuleRef program, const char *path) {
  auto &target = *reinterpret_cast<TargetMachine *>(machine);
  Module &module = *unwrap(program);
  if (path)
    if (Error failed = take(module, path, /*memory=*/false))
      return refuse(Twine(path) + ": " + toString(std::move(failed)));
  describeMemory(module);
  askByName(module);
  static bool set = [] {
    auto &options = cl::getRegisteredOptions();
    auto give = [&](StringRef name, StringRef value) {
      auto found = options.find(name);
      return found != options.end() && !found->second->addOccurrence(0, name, value);
    };
    // LLVM adds the parts of a vector to a `float` in their order, so a sum of them is the same as one by one.
    bool ordered = give("force-ordered-reductions", "true");
    // A sum of a few bytes takes more to gather them in a vector than to add them one by one.
    bool alone = give("slp-vectorize-hor", "false");
    // A processor reads code in rows of bytes, so a block that only jumps lead to starts at a multiple of 16, as gcc has
    // it. Else a `match` in a loop waits for the code of each case.
    bool aligned = give("align-all-nofallthru-blocks", "4");
    // Numbers that are put together and taken apart again take more registers than there are.
    bool worthy = give("slp-threshold", "1");
    // A loop that fills a list with the room for it gets a copy that never asks for more.
    return give("unswitch-threshold", "500") && ordered && alone && aligned && worthy;
  }();
  (void)set;
  PipelineTuningOptions tuning;
  tuning.LoopVectorization = tuning.SLPVectorization = tuning.LoopInterleaving = tuning.LoopUnrolling = true;
  run(target, module, tuning, [](PassBuilder &builder) {
    builder.registerPipelineStartEPCallback([](ModulePassManager &passes, OptimizationLevel) {
      passes.addPass(createModuleToFunctionPassAdaptor(WholeBools()));
    });
    builder.registerCGSCCOptimizerLateEPCallback(
        [](CGSCCPassManager &passes, OptimizationLevel) { passes.addPass(ShortFunctions()); });
    builder.registerScalarOptimizerLateEPCallback(
        [](FunctionPassManager &passes, OptimizationLevel) { passes.addPass(SplitValues()); });
    builder.registerOptimizerEarlyEPCallback([](ModulePassManager &passes, OptimizationLevel, ThinOrFullLTOPhase) {
      passes.addPass(Recursions());
      FunctionPassManager cleans;
      cleans.addPass(SROAPass(SROAOptions::ModifyCFG));
      cleans.addPass(SplitValues());
      cleans.addPass(WholeBools());
      cleans.addPass(SureSigns());
      cleans.addPass(EarlyCSEPass(/*UseMemorySSA=*/true));
      cleans.addPass(InstCombinePass());
      cleans.addPass(SimplifyCFGPass());
      cleans.addPass(GVNPass());
      // A list's length is one number now, so what the code asked about it before holds for the checks after it.
      cleans.addPass(ConstraintEliminationPass());
      cleans.addPass(JumpThreadingPass());
      cleans.addPass(SimplifyCFGPass());
      cleans.addPass(InstCombinePass());
      cleans.addPass(FlatArms());
      cleans.addPass(EarlyChecks());
      passes.addPass(createModuleToFunctionPassAdaptor(std::move(cleans)));
      passes.addPass(WideLoops());
    });
    builder.registerVectorizerStartEPCallback([](FunctionPassManager &passes, OptimizationLevel) {
      passes.addPass(MergedPhis());
      passes.addPass(OwnedLoops());
      passes.addPass(ForwardedReads());
      passes.addPass(KeptFields());
      passes.addPass(CheckedLoops());
      passes.addPass(SimplifyCFGPass());
      passes.addPass(WholeCases());
      passes.addPass(EarlyCSEPass());
      passes.addPass(InstCombinePass());
      // A loop that fills or copies a list is one that LLVM knows only now that its checks are gone.
      passes.addPass(createFunctionToLoopPassAdaptor(LoopIdiomRecognizePass()));
    });
    builder.registerOptimizerLastEPCallback([](ModulePassManager &passes, OptimizationLevel, ThinOrFullLTOPhase) {
      FunctionPassManager last;
      last.addPass(Divisions());
      last.addPass(ShortFactors());
      last.addPass(EarlyCSEPass());
      last.addPass(SplitExits());
      last.addPass(Halves());
      passes.addPass(createModuleToFunctionPassAdaptor(std::move(last)));
    });
    return builder.buildPerModuleDefaultPipeline(OptimizationLevel::O3);
  });
  if (!path)
    return nullptr;
  if (Error failed = take(module, path, /*memory=*/true))
    return refuse(Twine(path) + ": " + toString(std::move(failed)));
  run(target, module, tuning, [&](PassBuilder &) {
    ModulePassManager passes = takeMemoryIn(module);
    passes.addPass(EliminateAvailableExternallyPass());
    passes.addPass(GlobalDCEPass());
    return passes;
  });
  return nullptr;
}

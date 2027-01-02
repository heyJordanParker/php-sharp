// The one object of a program in WebAssembly: the program's code with what it calls of the runtime's bitcode, optimized as
// a whole, so nothing is in it that the program doesn't run.
#include "llvm-c/Core.h"
#include "llvm-c/TargetMachine.h"

#include "llvm/ADT/StringSet.h"
#include "llvm/Bitcode/BitcodeReader.h"
#include "llvm/IR/DebugInfo.h"
#include "llvm/IR/IRBuilder.h"
#include "llvm/IR/InstIterator.h"
#include "llvm/IR/IntrinsicInst.h"
#include "llvm/IR/LegacyPassManager.h"
#include "llvm/IR/MDBuilder.h"
#include "llvm/IR/Module.h"
#include "llvm/IR/Verifier.h"
#include "llvm/Linker/Linker.h"
#include "llvm/Passes/PassBuilder.h"
#include "llvm/Support/FileSystem.h"
#include "llvm/Support/MemoryBuffer.h"
#include "llvm/Support/raw_ostream.h"
#include "llvm/Target/TargetMachine.h"
#include "llvm/Transforms/IPO/GlobalDCE.h"
#include "llvm/Transforms/IPO/Internalize.h"
#include "llvm/Transforms/Utils/BasicBlockUtils.h"

#include <string>

using namespace llvm;

namespace {

char *refuse(const Twine &why) { return LLVMCreateMessage(why.str().c_str()); }

// Writes the body of a function that takes what the program passes and calls `real` with what it takes. On a machine of
// 64 bits both are the same registers. Here a length is half an `int`, and a struct is passed by its address. It gives
// whether the one can be made of the other.
bool passes(Function &taken, Function &real) {
  const DataLayout &layout = taken.getDataLayout();
  IRBuilder<> builder(BasicBlock::Create(taken.getContext(), "entry", &taken));
  // What the program passes, each part of a struct on its own.
  SmallVector<Value *> given;
  auto take = [&](auto &&self, Value *value) -> void {
    auto *parts = dyn_cast<StructType>(value->getType());
    if (!parts)
      return given.push_back(value);
    for (unsigned part = 0; part < parts->getNumElements(); part++)
      self(self, builder.CreateExtractValue(value, part));
  };
  for (Argument &argument : taken.args())
    take(take, &argument);
  SmallVector<Value *> arguments;
  Value *result = nullptr;
  unsigned next = 0;
  for (Argument &parameter : real.args()) {
    if (parameter.hasStructRetAttr()) {
      result = builder.CreateAlloca(parameter.getParamStructRetType());
      arguments.push_back(result);
      continue;
    }
    if (next == given.size())
      return false;
    Type *wanted = parameter.getType(), *has = given[next]->getType();
    uint64_t size = parameter.hasByValAttr() ? layout.getTypeAllocSize(parameter.getParamByValType()).getFixedValue()
                                             : parameter.getDereferenceableBytes();
    if (wanted == has && !parameter.hasByValAttr()) {
      arguments.push_back(given[next++]);
    } else if (wanted->isIntegerTy() && has->isIntegerTy()) {
      unsigned to = wanted->getIntegerBitWidth(), from = has->getIntegerBitWidth();
      Value *value = given[next++];
      // A number no address reaches stays one that none does.
      if (to < from && to > 1)
        value = builder.CreateBinaryIntrinsic(Intrinsic::umin, value,
                                              ConstantInt::get(has, APInt::getLowBitsSet(from, to)));
      arguments.push_back(builder.CreateZExtOrTrunc(value, wanted));
    } else if (wanted->isPointerTy() && size > 0) {
      AllocaInst *held = builder.CreateAlloca(ArrayType::get(builder.getInt64Ty(), (size + 7) / 8));
      for (uint64_t at = 0; at < size; next++) {
        if (next == given.size())
          return false;
        builder.CreateStore(given[next], builder.CreateConstGEP1_64(builder.getInt8Ty(), held, at));
        // Each part takes the eight bytes of an `int`, as sharp/runtime lays it out.
        at += std::max<uint64_t>(layout.getTypeAllocSize(given[next]->getType()), 8);
      }
      arguments.push_back(held);
    } else {
      return false;
    }
  }
  if (next != given.size())
    return false;
  Value *gives = builder.CreateCall(&real, arguments);
  Type *wanted = taken.getReturnType();
  if (wanted->isVoidTy())
    builder.CreateRetVoid();
  else if (result)
    builder.CreateRet(builder.CreateLoad(wanted, result));
  else if (gives->getType() == wanted)
    builder.CreateRet(gives);
  else if (gives->getType()->isIntegerTy() && wanted->isIntegerTy())
    // The `usize::MAX` that says there is none stays the -1 compiled code reads, and no length is past `isize::MAX`.
    builder.CreateRet(real.hasRetAttribute(Attribute::ZExt) ? builder.CreateZExtOrTrunc(gives, wanted)
                                                           : builder.CreateSExtOrTrunc(gives, wanted));
  else
    return false;
  return true;
}

// Has the program call each function of the runtime as the runtime takes it. It gives why one can't be, or nothing.
std::string fit(Module &program, const Module &runtime) {
  for (Function &declared : make_early_inc_range(program)) {
    const Function *real = declared.isDeclaration() ? runtime.getFunction(declared.getName()) : nullptr;
    if (!real || real->getFunctionType() == declared.getFunctionType())
      continue;
    std::string name = declared.getName().str();
    declared.setName(name + ".passed");
    Function *called = Function::Create(real->getFunctionType(), GlobalValue::ExternalLinkage, name, program);
    called->setAttributes(real->getAttributes());
    Function *taken = Function::Create(declared.getFunctionType(), GlobalValue::InternalLinkage, name + ".takes", program);
    taken->addFnAttr(Attribute::AlwaysInline);
    if (!passes(*taken, *called)) {
      std::string why;
      raw_string_ostream(why) << name << " takes " << *real->getFunctionType() << ", and the program calls it as "
                              << *declared.getFunctionType();
      return why;
    }
    declared.replaceAllUsesWith(taken);
    declared.eraseFromParent();
  }
  return "";
}

// Writes what declares PHP's own classes and functions that a text of the program names, as src/wasm/named.rs of the
// runtime says. `names` holds each such text in small letters on a line.
void declareNamed(Module &program, const Module &runtime, StringRef names) {
  LLVMContext &context = program.getContext();
  Type *nothing = Type::getVoidTy(context);
  Function *declares = Function::Create(FunctionType::get(nothing, false), GlobalValue::ExternalLinkage,
                                        "sharp_declare_named", program);
  IRBuilder<> builder(BasicBlock::Create(context, "", declares));
  auto declared = [&](const Function &real) {
    return program.getOrInsertFunction(real.getName(), real.getFunctionType(), real.getAttributes());
  };
  SmallVector<StringRef> texts;
  names.split(texts, '\n', -1, false);
  // These give an object of a class the program doesn't name.
  for (const Function &function : program)
    for (auto [row, gives] : {std::pair("sharp_row_date_", "datetime"), {"sharp_row_timezone_", "datetimezone"},
                              {"sharp_row_hash_init", "hashcontext"}})
      if (function.getName().starts_with(row) && !function.use_empty())
        texts.push_back(gives);
  for (StringRef name : texts) {
    // LLVM merged those that do the same, and names the others after the one it kept.
    auto kept = [&](const Twine &symbol) {
      const GlobalValue *given = runtime.getNamedValue(symbol.str());
      return given ? cast<Function>(given->getAliaseeObject()) : nullptr;
    };
    if (const Function *classes = kept("sharp_declare_class_" + name))
      builder.CreateCall(declared(*classes));
    if (const Function *row = kept("sharp_named_" + name))
      builder.CreateCall(declared(*runtime.getFunction("sharp_declare_row")), {builder.CreateCall(declared(*row))});
  }
  builder.CreateRetVoid();
}

// Leaves out each call of `declare.names` that is marked as kept by a class's table where nothing else the program
// reaches holds the table: no object of the class is ever made, so nothing asks for its methods.
void forgetNames(Module &program) {
  constexpr StringLiteral keptBy = "kept-by";
  DenseSet<const Constant *> reached;
  SmallVector<const Constant *> open;
  DenseMap<const Constant *, SmallVector<CallBase *>> waiting;
  auto reach = [&](const Value *value) {
    if (auto *constant = dyn_cast<Constant>(value); constant && reached.insert(constant).second)
      open.push_back(constant);
  };
  auto reachOperands = [&](const User &user) {
    for (const Use &use : user.operands())
      reach(use);
  };
  for (const GlobalValue &value : program.global_values())
    if (!value.isDeclaration() && !value.hasLocalLinkage())
      reach(&value);
  while (!open.empty()) {
    const Constant *next = open.pop_back_val();
    reachOperands(*next);
    if (auto found = waiting.find(next); found != waiting.end()) {
      SmallVector<CallBase *> calls = std::move(found->second);
      waiting.erase(found);
      for (const CallBase *call : calls)
        reachOperands(*call);
    }
    if (auto *function = dyn_cast<Function>(next))
      for (const Instruction &instruction : instructions(*function)) {
        auto *call = dyn_cast<CallBase>(&instruction);
        Attribute mark = call ? call->getFnAttr(keptBy) : Attribute();
        const GlobalVariable *table = mark.isValid() ? program.getNamedGlobal(mark.getValueAsString()) : nullptr;
        if (table && !reached.contains(table))
          waiting[table].push_back(const_cast<CallBase *>(call));
        else
          reachOperands(instruction);
      }
  }
  for (auto &[table, calls] : waiting)
    for (CallBase *call : calls)
      call->eraseFromParent();
}

// Has each panic of Rust's own library say what it holds of its message, and where it is, and end the program. Rust would
// format the message, by code that is larger than most programs. A panic the runtime writes says its whole message.
void panicShortly(Module &module) {
  Function *says = module.getFunction("sharp_panicked"), *whole = module.getFunction("sharp_panicked_saying");
  PointerType *pointer = PointerType::getUnqual(module.getContext());
  Value *none = ConstantPointerNull::get(pointer), *zero = ConstantInt::get(Type::getInt32Ty(module.getContext()), 0);
  auto calls = [](Function &function, Function *called, ArrayRef<Value *> arguments) {
    function.deleteBody();
    IRBuilder<> builder(BasicBlock::Create(function.getContext(), "", &function));
    builder.CreateCall(called, arguments);
    builder.CreateUnreachable();
  };
  for (Function &function : module) {
    StringRef name = function.getName();
    // Rust mangles the crate into the name, and a place has four words.
    bool owned = name.starts_with("_R") && (name.contains("4core") || name.contains("5alloc") || name.contains("3std") ||
                                             name.contains("7___rustc"));
    if (function.isDeclaration() || !function.doesNotReturn() || !owned)
      continue;
    if (name.contains("17rust_begin_unwind")) {
      calls(function, whole, {function.getArg(0)});
      continue;
    }
    if (name.contains("17capacity_overflow") && function.arg_empty()) {
      calls(function, says, {none, zero, none});
      continue;
    }
    if (name.contains("9panic_fmt") || name.contains("13sharp_runtime") || function.arg_empty())
      continue;
    Argument &place = *std::prev(function.arg_end());
    if (!place.getType()->isPointerTy() || place.getDereferenceableBytes() != 16)
      continue;
    Value *text = none, *length = zero;
    if (function.arg_size() == 3 && function.getArg(0)->getType()->isPointerTy() &&
        function.getArg(1)->getType()->isIntegerTy(32) && !name.contains("fmt"))
      text = function.getArg(0), length = function.getArg(1);
    calls(function, says, {text, length, &place});
  }
}

// Has each product of two `int`s that both fit in 32 bits be one multiplication, as it can't overflow. WebAssembly has no
// wider product, so any other one calls a function that works it out in parts.
void multiplyShortly(Module &module) {
  SmallVector<IntrinsicInst *> products;
  for (Function &function : module)
    for (Instruction &instruction : instructions(function))
      if (auto *product = dyn_cast<IntrinsicInst>(&instruction);
          product && product->getIntrinsicID() == Intrinsic::smul_with_overflow &&
          product->getArgOperand(0)->getType()->isIntegerTy(64))
        products.push_back(product);
  if (products.empty())
    return;
  LLVMContext &context = module.getContext();
  Type *integer = Type::getInt64Ty(context);
  Function *wide = Function::Create(FunctionType::get(products[0]->getType(), {integer, integer}, false),
                                    GlobalValue::InternalLinkage, "sharp_wide_product", module);
  for (Attribute::AttrKind kind : {Attribute::NoInline, Attribute::Cold, Attribute::NoUnwind, Attribute::OptimizeForSize})
    wide->addFnAttr(kind);
  wide->setMemoryEffects(MemoryEffects::none());
  IRBuilder<> builder(BasicBlock::Create(context, "", wide));
  builder.CreateRet(
      builder.CreateBinaryIntrinsic(Intrinsic::smul_with_overflow, wide->getArg(0), wide->getArg(1)));
  for (IntrinsicInst *product : products) {
    builder.SetInsertPoint(product);
    Value *one = product->getArgOperand(0), *other = product->getArgOperand(1), *half = builder.getInt64(1LL << 31);
    Value *either = builder.CreateOr(builder.CreateAdd(one, half), builder.CreateAdd(other, half));
    Instruction *fits, *past;
    SplitBlockAndInsertIfThenElse(builder.CreateICmpULT(either, builder.getInt64(1LL << 32)), product, &fits, &past,
                                  MDBuilder(context).createLikelyBranchWeights());
    builder.SetInsertPoint(fits);
    Value *whole = builder.CreateInsertValue(
        ConstantStruct::getNullValue(product->getType()), builder.CreateNSWMul(one, other), 0);
    builder.SetInsertPoint(past);
    Value *parts = builder.CreateCall(wide, {one, other});
    builder.SetInsertPoint(product);
    PHINode *either_way = builder.CreatePHI(product->getType(), 2);
    either_way->addIncoming(whole, fits->getParent());
    either_way->addIncoming(parts, past->getParent());
    product->replaceAllUsesWith(either_way);
    product->eraseFromParent();
  }
}

// The signature a function has in WebAssembly, where an address and each int of 32 bits or fewer are one type, a struct is
// its parts, and one that gives several values writes them to an address instead.
std::string signature(FunctionType &type) {
  std::string taken, given;
  auto tell = [](auto &&self, Type *part, std::string &told) -> void {
    if (auto *parts = dyn_cast<StructType>(part)) {
      for (Type *inner : parts->elements())
        self(self, inner, told);
    } else if (auto *list = dyn_cast<ArrayType>(part)) {
      for (uint64_t at = 0; at < list->getNumElements(); at++)
        self(self, list->getElementType(), told);
    } else if (part->isIntegerTy() && part->getIntegerBitWidth() > 32) {
      told.append((part->getIntegerBitWidth() + 63) / 64, 'l');
    } else if (!part->isVoidTy()) {
      told.push_back(part->isDoubleTy() ? 'd' : part->isFloatTy() ? 'f' : 'i');
    }
  };
  tell(tell, type.getReturnType(), given);
  if (given.size() > 1)
    given.clear(), taken = "i";
  for (Type *part : type.params())
    tell(tell, part, taken);
  if (type.isVarArg())
    taken.push_back('i');
  return given + "=" + taken;
}

// Takes out each function that only data names where no call through an address has its signature: such a call would trap,
// and no host sees the table of them. The tables of objects name what frees, compares and writes each kind, and most
// programs do only some of that.
void forgetUncalled(Module &module, ModuleAnalysisManager &modules) {
  auto through = [](const User *user) {
    auto *call = dyn_cast<CallBase>(user);
    return call && !call->getCalledFunction() ? call : nullptr;
  };
  for (bool changed = true; changed;) {
    changed = false;
    StringSet<> called;
    for (Function &function : module)
      for (Instruction &instruction : instructions(function))
        if (const CallBase *call = through(&instruction))
          called.insert(signature(*call->getFunctionType()));
    Function *never = nullptr;
    for (Function &function : make_early_inc_range(module)) {
      if (function.isDeclaration() || !function.hasLocalLinkage() || called.contains(signature(*function.getFunctionType())))
        continue;
      bool named = false;
      function.replaceUsesWithIf(
          [&] {
            if (!never) {
              never = module.getFunction("sharp_never_called");
              if (!never) {
                never = Function::Create(FunctionType::get(Type::getVoidTy(module.getContext()), false),
                                         GlobalValue::InternalLinkage, "sharp_never_called", module);
                new UnreachableInst(module.getContext(), BasicBlock::Create(module.getContext(), "", never));
              }
            }
            return never;
          }(),
          [&](Use &use) {
            auto *call = dyn_cast<CallBase>(use.getUser());
            bool direct = call && call->isCallee(&use);
            named |= !direct && &function != never;
            return !direct && &function != never;
          });
      changed |= named;
    }
    if (changed)
      GlobalDCEPass().run(module, modules);
  }
}

} // namespace

// Writes the object of `program` with the runtime's bitcode at `runtime` to `object`. `names` is what declareNamed takes.
// It gives null, or a message LLVMDisposeMessage frees.
extern "C" char *sharp_write_module(LLVMTargetMachineRef machine, LLVMModuleRef program, const char *runtime,
                                    const char *names, const char *object) {
  auto &target = *reinterpret_cast<TargetMachine *>(machine);
  Module &module = *unwrap(program);
  StripDebugInfo(module);
  auto file = MemoryBuffer::getFile(runtime);
  if (!file)
    return refuse(Twine(runtime) + ": " + file.getError().message());
  auto read = getOwningLazyBitcodeModule(std::move(*file), module.getContext());
  if (!read)
    return refuse(Twine(runtime) + ": " + toString(read.takeError()));
  Module &library = **read;
  library.setTargetTriple(module.getTargetTriple());
  library.setDataLayout(module.getDataLayout());
  if (std::string why = fit(module, library); !why.empty())
    return refuse(why);
  // A module runs one thread, so what each thread has its own of is one.
  for (GlobalVariable &variable : module.globals())
    variable.setThreadLocal(false);
  // What the program defines takes the place of the runtime's.
  for (Function &function : module)
    if (Function *other = function.isDeclaration() || function.hasLocalLinkage() ? nullptr
                                                                                  : library.getFunction(function.getName()))
      other->setLinkage(GlobalValue::WeakAnyLinkage);
  for (const char *list : {"llvm.used", "llvm.compiler.used"})
    if (GlobalVariable *held = library.getGlobalVariable(list))
      held->eraseFromParent();
  forgetNames(module);
  declareNamed(module, library, names);
  // The panic's own functions are called by name only once the runtime stands in the module.
  for (const char *says : {"sharp_panicked", "sharp_panicked_saying"})
    module.getOrInsertFunction(says, library.getFunction(says)->getFunctionType());
  if (Linker::linkModules(module, std::move(*read), Linker::LinkOnlyNeeded))
    return refuse("LLVM can't link the runtime into the program");
  panicShortly(module);
  if (Function *room = module.getFunction("sharp_module_room"))
    room->addFnAttr("wasm-export-name", "$room");
  internalizeModule(module, [](const GlobalValue &value) {
    auto *function = dyn_cast<Function>(&value);
    return function && function->hasFnAttribute("wasm-export-name");
  });
  for (Function &function : module)
    if (!function.isDeclaration()) {
      function.removeFnAttr("target-cpu");
      function.removeFnAttr("target-features");
      function.addFnAttr(Attribute::OptimizeForSize);
      function.addFnAttr("target-cpu", target.getTargetCPU());
      function.addFnAttr("target-features", target.getTargetFeatureString());
    }
  if (std::string why; true) {
    raw_string_ostream said(why);
    if (verifyModule(module, &said))
      return refuse(why);
  }

  LoopAnalysisManager loops;
  FunctionAnalysisManager functions;
  CGSCCAnalysisManager components;
  ModuleAnalysisManager modules;
  PipelineTuningOptions tuning;
  tuning.LoopVectorization = tuning.SLPVectorization = tuning.LoopInterleaving = tuning.LoopUnrolling = false;
  PassBuilder builder(&target, tuning);
  builder.registerModuleAnalyses(modules);
  builder.registerCGSCCAnalyses(components);
  builder.registerFunctionAnalyses(functions);
  builder.registerLoopAnalyses(loops);
  builder.crossRegisterProxies(loops, functions, components, modules);
  builder.buildPerModuleDefaultPipeline(OptimizationLevel::O2).run(module, modules);
  multiplyShortly(module);
  // The products' new branches are in no analysis the first pipeline kept.
  modules.clear();
  functions.clear();
  components.clear();
  loops.clear();
  forgetUncalled(module, modules);
  modules.clear();
  builder.buildLTODefaultPipeline(OptimizationLevel::O2, nullptr).run(module, modules);
  forgetUncalled(module, modules);

  std::error_code failed;
  raw_fd_ostream out(object, failed, sys::fs::OF_None);
  if (failed)
    return refuse(Twine(object) + ": " + failed.message());
  target.Options.FunctionSections = target.Options.DataSections = true;
  legacy::PassManager writes;
  if (target.addPassesToEmitFile(writes, out, nullptr, CodeGenFileType::ObjectFile))
    return refuse("LLVM writes no object for WebAssembly");
  writes.run(module);
  return nullptr;
}

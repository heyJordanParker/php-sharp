// Gives each function with a loop that calculates with floats a copy for the processors that do more of them at once.
//
// An executable runs on every x86-64 processor, so its code may use no instruction that came later, and calculates two
// floats at a time. Almost every one since 2013 does four. So such a function is there twice, and which of the two runs
// is asked as it is called. The code for each is what the program says, down to the last bit of each float: no
// multiplication is fused with an addition.

#include "loops.h"

#include "llvm/ADT/DenseMap.h"
#include "llvm/ADT/SetVector.h"
#include "llvm/Analysis/LoopInfo.h"
#include "llvm/Analysis/ScalarEvolution.h"
#include "llvm/Analysis/ScalarEvolutionExpressions.h"
#include "llvm/IR/IRBuilder.h"
#include "llvm/IR/IntrinsicInst.h"
#include "llvm/IR/MDBuilder.h"
#include "llvm/IR/Module.h"
#include "llvm/TargetParser/Triple.h"
#include "llvm/Transforms/Utils/Cloning.h"
#include "llvm/Transforms/Utils/LoopUtils.h"

using namespace llvm;

namespace {

// The processors that `sharp_ask_width` of the runtime knows as wide, and what it says of one.
constexpr StringLiteral Wide = "x86-64-v3";
constexpr uint8_t IsNarrow = 1, IsWide = 2;

bool calculates(const BasicBlock &block) {
  return any_of(block, [](const Instruction &instruction) {
    return instruction.getType()->isFPOrFPVectorTy() && isa<BinaryOperator, CastInst>(instruction);
  });
}

// The functions with a loop that calculates with floats, and those that calculate with floats for one of them.
SetVector<Function *> chosen(Module &module, FunctionAnalysisManager &functions) {
  SetVector<Function *> found;
  for (Function &function : module)
    if (!function.isDeclaration() && !function.hasAvailableExternallyLinkage())
      for (const BasicBlock &block : function)
        if (functions.getResult<LoopAnalysis>(function).getLoopFor(&block) && calculates(block))
          found.insert(&function);
  for (size_t at = 0; at < found.size(); ++at)
    for (const BasicBlock &block : *found[at])
      for (const Instruction &instruction : block)
        if (auto *call = dyn_cast<CallInst>(&instruction))
          if (Function *called = call->getCalledFunction();
              called && !called->isDeclaration() && !called->hasAvailableExternallyLinkage() && any_of(*called, calculates))
            found.insert(called);
  return found;
}

// Whether the loop reads or writes places that it picks turn by turn: by a number it reads, or by one it holds within
// limits.
bool picks(const Loop &loop, ScalarEvolution &evolution) {
  auto isPicked = [&](const SCEV *part) {
    auto *read = dyn_cast<SCEVUnknown>(part);
    return (isa<SCEVMinMaxExpr>(part) || (read && isa<LoadInst>(read->getValue()) && read->getType()->isIntegerTy())) &&
           !evolution.isLoopInvariant(part, &loop);
  };
  for (BasicBlock *block : loop.blocks())
    for (Instruction &instruction : *block)
      if (Value *place = getLoadStorePointerOperand(&instruction);
          place && !loop.isLoopInvariant(place) && SCEVExprContains(evolution.getSCEV(place), isPicked))
        return true;
  return false;
}

// Has a loop that picks its places take one float at a time. LLVM would take four, which wins little even once the loop
// has enough turns, and asks before each run of it whether it has.
void keepSingle(Function &function, FunctionAnalysisManager &functions) {
  auto &evolution = functions.getResult<ScalarEvolutionAnalysis>(function);
  for (Loop *loop : functions.getResult<LoopAnalysis>(function).getLoopsInPreorder())
    if (loop->isInnermost() && picks(*loop, evolution))
      for (const char *kind : {"llvm.loop.vectorize.width", "llvm.loop.interleave.count"})
        addStringMetadataToLoop(loop, kind, 1);
}

// Has the calls in the function that are of one with a copy call that copy.
void callCopies(Function &function, const DenseMap<const Function *, Function *> &copies) {
  for (BasicBlock &block : function)
    for (Instruction &instruction : block)
      if (auto *call = dyn_cast<CallInst>(&instruction))
        if (Function *copy = copies.lookup(call->getCalledFunction()))
          call->setCalledFunction(copy);
}

// Moves the body to a function of its own, which only this one and its like call.
Function *moveOut(Function &function) {
  Function *moved = Function::Create(function.getFunctionType(), GlobalValue::InternalLinkage, function.getAddressSpace(),
                                     function.getName() + ".narrow");
  function.getParent()->getFunctionList().insertAfter(function.getIterator(), moved);
  moved->copyAttributesFrom(&function);
  moved->setLinkage(GlobalValue::InternalLinkage);
  moved->splice(moved->begin(), &function);
  for (auto [from, to] : zip(function.args(), moved->args())) {
    from.replaceAllUsesWith(&to);
    to.takeName(&from);
  }
  moved->setSubprogram(function.getSubprogram());
  function.setSubprogram(nullptr);
  return moved;
}

void callOne(Function &function, Function *narrow, Function *wide) {
  Module &module = *function.getParent();
  LLVMContext &context = module.getContext();
  Type *byte = Type::getInt8Ty(context);
  auto block = [&](const char *name) { return BasicBlock::Create(context, name, &function); };
  auto *entry = block("entry"), *others = block("others"), *asks = block("asks"), *runs = block("wide"),
       *stays = block("narrow");
  MDNode *likely = MDBuilder(context).createLikelyBranchWeights();
  IRBuilder<> builder(entry);
  Value *width = builder.CreateLoad(byte, module.getOrInsertGlobal("sharp_width", byte));
  builder.CreateCondBr(builder.CreateICmpEQ(width, builder.getInt8(IsWide)), runs, others, likely);
  builder.SetInsertPoint(others);
  builder.CreateCondBr(builder.CreateICmpEQ(width, builder.getInt8(IsNarrow)), stays, asks, likely);
  builder.SetInsertPoint(asks);
  Value *asked = builder.CreateCall(module.getOrInsertFunction("sharp_ask_width", byte));
  builder.CreateCondBr(builder.CreateICmpEQ(asked, builder.getInt8(IsWide)), runs, stays, likely);
  SmallVector<Value *> arguments;
  for (Argument &argument : function.args())
    arguments.push_back(&argument);
  for (auto [at, called] : {std::pair(runs, wide), std::pair(stays, narrow)}) {
    builder.SetInsertPoint(at);
    CallInst *call = builder.CreateCall(called, arguments);
    call->setCallingConv(called->getCallingConv());
    call->setAttributes(called->getAttributes());
    call->setTailCallKind(CallInst::TCK_MustTail);
    function.getReturnType()->isVoidTy() ? builder.CreateRetVoid() : builder.CreateRet(call);
  }
}

} // namespace

PreservedAnalyses WideLoops::run(Module &module, ModuleAnalysisManager &analyses) {
  if (Triple(module.getTargetTriple()).getArch() != Triple::x86_64)
    return PreservedAnalyses::all();
  auto &functions = analyses.getResult<FunctionAnalysisManagerModuleProxy>(module).getManager();
  SetVector<Function *> found = chosen(module, functions);
  if (found.empty())
    return PreservedAnalyses::all();
  DenseMap<const Function *, Function *> narrow, wide;
  for (Function *function : found) {
    ValueToValueMapTy values;
    Function *copy = CloneFunction(function, values);
    copy->setName(function->getName() + ".wide");
    copy->setLinkage(GlobalValue::InternalLinkage);
    copy->addFnAttr("target-cpu", Wide);
    keepSingle(*copy, functions);
    wide[function] = copy;
    narrow[function] = moveOut(*function);
  }
  for (Function *function : found) {
    callCopies(*narrow[function], narrow);
    callCopies(*wide[function], wide);
    callOne(*function, narrow[function], wide[function]);
  }
  return PreservedAnalyses::none();
}

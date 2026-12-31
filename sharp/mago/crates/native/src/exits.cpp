// Has a loop that ends for one of two reasons ask for each with a branch of its own, where the code after it uses which.
//
// LLVM makes one branch of two that lead to the same place, so the search of `any()` works out as a value whether it found
// one, on each turn. With two branches the way out says it.

#include "loops.h"

#include "llvm/Analysis/LoopInfo.h"
#include "llvm/IR/Dominators.h"
#include "llvm/IR/IRBuilder.h"
#include "llvm/IR/PatternMatch.h"

using namespace llvm;
using namespace llvm::PatternMatch;

namespace {

// Whether one of the phis takes the value as the block ends.
bool isGiven(const Value *value, const BasicBlock &to, const BasicBlock &from) {
  return any_of(to.phis(), [&](const PHINode &phi) { return phi.getIncomingValueForBlock(&from) == value; });
}

// Has the phis take, for what they take from `block`, the same from `rest`, but for the two conditions, which hold there
// what the ways say.
void give(BasicBlock &to, BasicBlock &block, BasicBlock &rest, Value *first, bool isFirst, Value *second, bool isSecond) {
  for (PHINode &phi : to.phis()) {
    Value *value = phi.getIncomingValueForBlock(&block);
    if (value == first)
      value = ConstantInt::getBool(phi.getType(), isFirst);
    else if (value == second)
      value = ConstantInt::getBool(phi.getType(), isSecond);
    phi.addIncoming(value, &rest);
  }
}

} // namespace

PreservedAnalyses SplitExits::run(Function &function, FunctionAnalysisManager &analyses) {
  auto &loops = analyses.getResult<LoopAnalysis>(function);
  SmallVector<CondBrInst *> branches;
  for (BasicBlock &block : function)
    if (auto *branch = dyn_cast<CondBrInst>(block.getTerminator()); branch && loops.getLoopFor(&block))
      branches.push_back(branch);
  bool changed = false;
  for (CondBrInst *branch : branches) {
    Value *first, *second, *both = branch->getCondition();
    bool isEither = match(both, m_OneUse(m_LogicalOr(m_Value(first), m_Value(second))));
    if (!isEither && !match(both, m_OneUse(m_LogicalAnd(m_Value(first), m_Value(second)))))
      continue;
    BasicBlock *block = branch->getParent();
    // The first condition alone leads here, and `other` takes both to be the other way.
    BasicBlock *shared = branch->getSuccessor(isEither ? 0 : 1), *other = branch->getSuccessor(isEither ? 1 : 0);
    if (shared == other || first == second || !isGiven(first, *shared, *block))
      continue;
    BasicBlock *rest = BasicBlock::Create(function.getContext(), "", &function, block->getNextNode());
    give(*shared, *block, *rest, first, !isEither, second, isEither);
    give(*other, *block, *rest, first, !isEither, second, !isEither);
    for (PHINode &phi : shared->phis())
      if (phi.getIncomingValueForBlock(block) == first)
        phi.setIncomingValueForBlock(block, ConstantInt::getBool(phi.getType(), isEither));
    for (PHINode &phi : other->phis())
      phi.removeIncomingValue(block);
    IRBuilder<> builder(rest);
    builder.SetCurrentDebugLocation(branch->getDebugLoc());
    builder.CreateCondBr(second, branch->getSuccessor(0), branch->getSuccessor(1));
    branch->setCondition(first);
    branch->setSuccessor(isEither ? 1 : 0, rest);
    branch->setMetadata(LLVMContext::MD_prof, nullptr);
    if (auto *made = dyn_cast<Instruction>(both))
      made->eraseFromParent();
    changed = true;
  }
  return changed ? PreservedAnalyses::none() : PreservedAnalyses::all();
}

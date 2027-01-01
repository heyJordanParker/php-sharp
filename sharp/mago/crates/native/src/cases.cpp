// Has a `match` over all cases of an enum end in its last case where it ends in "any other".
//
// The code compares with each case but the last, which LLVM takes for a way that any number may go. What a field says of
// its numbers leaves one of them for it, so the table that LLVM makes of the `match` has a place for each, and no read of
// it asks first whether the number is in the table.

#include "loops.h"

#include "llvm/Analysis/LazyValueInfo.h"
#include "llvm/IR/ConstantRange.h"
#include "llvm/IR/Constants.h"
#include "llvm/IR/Instructions.h"

using namespace llvm;

PreservedAnalyses WholeCases::run(Function &function, FunctionAnalysisManager &analyses) {
  constexpr uint64_t Most = 256;
  auto &values = analyses.getResult<LazyValueAnalysis>(function);
  SmallVector<std::pair<SwitchInst *, SmallVector<ConstantInt *, 1>>> whole;
  for (BasicBlock &block : function) {
    auto *cases = dyn_cast<SwitchInst>(block.getTerminator());
    if (!cases || isa<UnreachableInst>(cases->getDefaultDest()->getFirstNonPHIOrDbg()))
      continue;
    Value *number = cases->getCondition();
    ConstantRange range = values.getConstantRange(number, cases, /*UndefAllowed=*/false);
    if (range.isFullSet() || range.isEmptySet() || range.isSizeLargerThan(Most))
      continue;
    SmallVector<ConstantInt *, 1> missing;
    for (APInt at = range.getLower(); at != range.getUpper() && missing.size() < 2; ++at) {
      auto *held = ConstantInt::get(function.getContext(), at);
      if (cases->findCaseValue(held) == cases->case_default())
        missing.push_back(held);
    }
    if (missing.size() < 2)
      whole.push_back({cases, missing});
  }
  for (auto &[cases, missing] : whole) {
    BasicBlock *block = cases->getParent(), *rest = cases->getDefaultDest();
    if (missing.empty())
      rest->removePredecessor(block);
    else
      cases->addCase(missing.front(), rest);
    BasicBlock *never = BasicBlock::Create(function.getContext(), "", &function);
    new UnreachableInst(function.getContext(), never);
    cases->setDefaultDest(never);
    cases->setMetadata(LLVMContext::MD_prof, nullptr);
  }
  return whole.empty() ? PreservedAnalyses::all() : PreservedAnalyses::none();
}

// Asks of the number that is multiplied by 3, 5 or 9 whether the product fits, and not of the product.
//
// A multiplication that says whether its result overflowed takes three cycles, and the next step of the code waits for
// it. A processor adds a number to its double, its fourfold or its eightfold in one, but says nothing of an overflow
// then. The product fits where the number is no larger than the largest one divided by the factor, which is a comparison
// that nothing waits for.

#include "loops.h"

#include "llvm/Analysis/AssumptionCache.h"
#include "llvm/Analysis/ValueTracking.h"
#include "llvm/IR/Dominators.h"
#include "llvm/IR/IRBuilder.h"
#include "llvm/IR/IntrinsicInst.h"
#include "llvm/IR/PatternMatch.h"

using namespace llvm;
using namespace llvm::PatternMatch;

PreservedAnalyses ShortFactors::run(Function &function, FunctionAnalysisManager &analyses) {
  SmallVector<std::pair<WithOverflowInst *, uint64_t>> found;
  for (BasicBlock &block : function)
    for (Instruction &instruction : block) {
      uint64_t by = 0;
      if (match(&instruction, m_Intrinsic<Intrinsic::smul_with_overflow>(m_Value(), m_ConstantInt(by))) &&
          instruction.getOperand(0)->getType()->isIntegerTy(64) && (by == 3 || by == 5 || by == 9) &&
          all_of(instruction.users(), [](User *user) { return isa<ExtractValueInst>(user); }))
        found.push_back({cast<WithOverflowInst>(&instruction), by});
    }
  if (found.empty())
    return PreservedAnalyses::all();
  auto &dominators = analyses.getResult<DominatorTreeAnalysis>(function);
  auto &assumptions = analyses.getResult<AssumptionAnalysis>(function);
  for (auto [checked, by] : found) {
    IRBuilder<> builder(checked);
    Value *number = checked->getLHS();
    uint64_t most = uint64_t(INT64_MAX) / by;
    bool isNatural =
        isKnownNonNegative(number, SimplifyQuery(function.getDataLayout(), &dominators, &assumptions, checked));
    Value *overflows = isNatural ? builder.CreateICmpUGT(number, builder.getInt64(most))
                                 : builder.CreateICmpUGT(builder.CreateAdd(number, builder.getInt64(most)),
                                                         builder.getInt64(2 * most));
    Value *product = builder.CreateMul(number, builder.getInt64(by));
    for (User *user : make_early_inc_range(checked->users())) {
      auto *part = cast<ExtractValueInst>(user);
      part->replaceAllUsesWith(part->getIndices()[0] == 0 ? product : overflows);
      part->eraseFromParent();
    }
    checked->eraseFromParent();
  }
  PreservedAnalyses kept;
  kept.preserveSet<CFGAnalyses>();
  return kept;
}

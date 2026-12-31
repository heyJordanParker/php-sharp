// Takes out the check of `abs()` and of `-` that can't fail, since the number is the difference of two others.
//
// No number is the negation of the least one, so each negation is checked for that one. A checked `a - b` with an `a` that
// is no less than 0 never gives it: at its least it is 0 less the largest number, which is one more than the least.

#include "loops.h"

#include "llvm/Analysis/AssumptionCache.h"
#include "llvm/Analysis/ValueTracking.h"
#include "llvm/IR/Dominators.h"
#include "llvm/IR/IntrinsicInst.h"
#include "llvm/IR/PatternMatch.h"

using namespace llvm;
using namespace llvm::PatternMatch;

namespace {

// Whether a check has the program at `place` only where the difference fits.
bool isChecked(const WithOverflowInst &difference, const Instruction &place, const DominatorTree &dominators) {
  for (const User *part : difference.users()) {
    auto *overflows = dyn_cast<ExtractValueInst>(part);
    if (!overflows || overflows->getIndices()[0] != 1)
      continue;
    for (const User *user : overflows->users())
      if (auto *branch = dyn_cast<CondBrInst>(user))
        if (dominators.dominates(BasicBlockEdge(branch->getParent(), branch->getSuccessor(1)), place.getParent()))
          return true;
  }
  return false;
}

// Whether a difference of the two that the program checked before the comparison is never the least number.
bool isMore(Value *left, Value *right, const ICmpInst &compare, const DominatorTree &dominators, const SimplifyQuery &query) {
  for (User *user : left->users()) {
    auto *difference = dyn_cast<WithOverflowInst>(user);
    if (difference && difference->getIntrinsicID() == Intrinsic::ssub_with_overflow && difference->getLHS() == left &&
        difference->getRHS() == right && isKnownNonNegative(left, query) && isChecked(*difference, compare, dominators))
      return true;
  }
  return false;
}

} // namespace

PreservedAnalyses SureSigns::run(Function &function, FunctionAnalysisManager &analyses) {
  auto &dominators = analyses.getResult<DominatorTreeAnalysis>(function);
  auto &assumptions = analyses.getResult<AssumptionAnalysis>(function);
  SmallVector<std::pair<ICmpInst *, bool>> known;
  for (BasicBlock &block : function)
    for (Instruction &instruction : block) {
      auto *compare = dyn_cast<ICmpInst>(&instruction);
      Value *number, *left, *right;
      if (!compare || !compare->isEquality() || !match(compare->getOperand(1), m_SignMask()))
        continue;
      number = compare->getOperand(0);
      SimplifyQuery query(function.getDataLayout(), &dominators, &assumptions, compare);
      // LLVM writes `a - b == least` as `(a ^ b) == least`.
      bool isMade = match(number, m_ExtractValue<0>(m_Intrinsic<Intrinsic::ssub_with_overflow>(m_Value(left), m_Value(right))));
      if (isMade ? isMore(left, right, *compare, dominators, query)
                 : match(number, m_Xor(m_Value(left), m_Value(right))) &&
                       (isMore(left, right, *compare, dominators, query) ||
                        isMore(right, left, *compare, dominators, query)))
        known.push_back({compare, compare->getPredicate() == CmpInst::ICMP_NE});
    }
  for (auto [compare, says] : known) {
    compare->replaceAllUsesWith(ConstantInt::getBool(compare->getType(), says));
    compare->eraseFromParent();
  }
  if (known.empty())
    return PreservedAnalyses::all();
  PreservedAnalyses preserved;
  preserved.preserveSet<CFGAnalyses>();
  return preserved;
}

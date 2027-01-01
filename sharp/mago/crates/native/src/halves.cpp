// Has a loop that goes on in one half of what is left take that half with no jump.
//
// A search in a sorted list asks each turn which half to go on in, and the answer is as likely one as the other. A
// processor guesses each jump, so it would be wrong every second turn, and then starts over. LLVM makes such a choice a
// jump unless it is told that nothing can guess it.

#include "loops.h"

#include "llvm/Analysis/LoopInfo.h"
#include "llvm/IR/PatternMatch.h"

using namespace llvm;
using namespace llvm::PatternMatch;

namespace {

// Whether `value` is worked out in the loop from half of something that changes each turn.
bool isOfHalf(Value *value, const Loop &loop, unsigned depth) {
  auto *instruction = dyn_cast<Instruction>(value);
  if (!instruction || !loop.contains(instruction) || depth > 4)
    return false;
  if (match(instruction, m_CombineOr(m_Shr(m_Value(), m_SpecificInt(1)), m_IDiv(m_Value(), m_SpecificInt(2)))))
    return !loop.isLoopInvariant(instruction->getOperand(0));
  if (!isa<BinaryOperator>(instruction) && !isa<CastInst>(instruction))
    return false;
  return any_of(instruction->operands(), [&](Value *of) { return isOfHalf(of, loop, depth + 1); });
}

// Whether the loop starts its next turn from the value.
bool goesAround(SelectInst &choice, const Loop &loop) {
  return any_of(choice.users(), [&](User *user) {
    auto *phi = dyn_cast<PHINode>(user);
    return phi && phi->getParent() == loop.getHeader();
  });
}

} // namespace

PreservedAnalyses Halves::run(Function &function, FunctionAnalysisManager &analyses) {
  LoopInfo &loops = analyses.getResult<LoopAnalysis>(function);
  MDNode *none = MDNode::get(function.getContext(), {});
  for (BasicBlock &block : function) {
    const Loop *loop = loops.getLoopFor(&block);
    if (!loop)
      continue;
    for (Instruction &instruction : block) {
      auto *choice = dyn_cast<SelectInst>(&instruction);
      if (choice && choice->getType()->isIntegerTy() && !loop->isLoopInvariant(choice->getCondition()) &&
          goesAround(*choice, *loop) &&
          (isOfHalf(choice->getTrueValue(), *loop, 0) || isOfHalf(choice->getFalseValue(), *loop, 0)))
        choice->setMetadata(LLVMContext::MD_unpredictable, none);
    }
  }
  return PreservedAnalyses::all();
}

// Has a short choice whose one way fails where a number overflows work both ways out, and take the one it needs.
//
// A processor that guesses a branch wrong loses the time of twenty additions. LLVM has `odd ? n * 3 : n / 2` work both
// out for that reason, but a check in one of them keeps it from doing so, since a branch stands there. So both ways are
// worked out first, and the check asks whether the way that is taken fails.

#include "loops.h"

#include "llvm/Analysis/ValueTracking.h"
#include "llvm/IR/Constants.h"
#include "llvm/IR/IRBuilder.h"
#include "llvm/IR/IntrinsicInst.h"
#include "llvm/IR/MDBuilder.h"
#include "llvm/IR/PatternMatch.h"
#include "llvm/IR/ProfDataUtils.h"
#include "llvm/Transforms/Utils/BasicBlockUtils.h"

using namespace llvm;
using namespace llvm::PatternMatch;

namespace {

// The most that both ways take together, and how many values they may give.
constexpr unsigned Work = 4;
constexpr unsigned Given = 2;

// One way of a choice: no block, a block, or one that checks and goes on in another.
struct Way {
  SmallVector<BasicBlock *, 2> blocks;
  CondBrInst *check = nullptr;
  BasicBlock *fails = nullptr;
  BasicBlock *after = nullptr;
  unsigned work = 0;

  // The way from the block on, or none where it does more than work out a few numbers.
  static std::optional<Way> from(BasicBlock *before, BasicBlock *block) {
    Way way;
    while (true) {
      if (block->getSinglePredecessor() != before || isa<PHINode>(block->front())) {
        way.after = block;
        return way;
      }
      for (Instruction &instruction : *block) {
        if (instruction.isTerminator())
          break;
        if (!isSafeToSpeculativelyExecute(&instruction) || instruction.mayReadFromMemory() || isSlow(instruction))
          return std::nullopt;
        way.work += !isa<ExtractValueInst>(instruction);
      }
      way.blocks.push_back(block);
      before = block;
      if (auto *goes = dyn_cast<UncondBrInst>(block->getTerminator())) {
        way.after = goes->getSuccessor();
        return way;
      }
      auto *check = dyn_cast<CondBrInst>(block->getTerminator());
      Value *checked;
      if (!check || way.check || !match(check->getCondition(), m_ExtractValue<1>(m_Value(checked))) ||
          !isa<WithOverflowInst>(checked))
        return std::nullopt;
      way.check = check;
      way.fails = check->getSuccessor(0);
      block = check->getSuccessor(1);
    }
  }

  static bool isSlow(const Instruction &instruction) {
    return instruction.isIntDivRem() || instruction.isFPDivRem() || instruction.getType()->isVectorTy() ||
           (isa<CallBase>(instruction) && !isa<WithOverflowInst>(instruction) && !isa<MinMaxIntrinsic>(instruction));
  }

  BasicBlock *last(BasicBlock *before) const { return blocks.empty() ? before : blocks.back(); }
};

bool flatten(BasicBlock &block, SmallVectorImpl<BasicBlock *> &unused) {
  auto *branch = dyn_cast<CondBrInst>(block.getTerminator());
  if (!branch || branch->getSuccessor(0) == branch->getSuccessor(1))
    return false;
  auto one = Way::from(&block, branch->getSuccessor(0)), other = Way::from(&block, branch->getSuccessor(1));
  if (!one || !other || one->after != other->after || one->after == &block || !one->check == !other->check ||
      one->work + other->work > Work || !one->work || !other->work)
    return false;
  const Way &checked = one->check ? *one : *other;
  BasicBlock *after = one->after, *fails = checked.fails;
  if (fails == after || fails == &block || is_contained(one->blocks, after) || is_contained(other->blocks, after))
    return false;
  // A branch that seldom goes one way is guessed right.
  uint64_t taken, not_taken;
  if (extractBranchWeights(*branch, taken, not_taken) && std::max(taken, not_taken) / 8 > std::min(taken, not_taken))
    return false;
  BasicBlock *from = one->last(&block), *to = other->last(&block);
  unsigned given = 0;
  for (PHINode &phi : after->phis())
    given += phi.getIncomingValueForBlock(from) != phi.getIncomingValueForBlock(to);
  if (given == 0 || given > Given)
    return false;

  for (const Way *way : {&*one, &*other})
    for (BasicBlock *each : way->blocks)
      for (Instruction &instruction : make_early_inc_range(*each))
        if (!instruction.isTerminator()) {
          instruction.dropUBImplyingAttrsAndMetadata();
          instruction.moveBefore(branch->getIterator());
        }
  // A number that is too large for the way that is not taken fails nothing.
  auto *unsure = BasicBlock::Create(block.getContext(), block.getName() + ".unsure", block.getParent(), after);
  IRBuilder<> builder(branch);
  Value *asks = branch->getCondition();
  for (PHINode &phi : after->phis()) {
    Value *first = phi.getIncomingValueForBlock(from), *second = phi.getIncomingValueForBlock(to);
    Value *either = first == second ? first : builder.CreateSelect(asks, first, second);
    phi.addIncoming(either, &block);
    phi.addIncoming(either, unsure);
  }
  for (PHINode &phi : fails->phis())
    phi.addIncoming(phi.getIncomingValueForBlock(checked.check->getParent()), unsure);
  CondBrInst *check = builder.CreateCondBr(checked.check->getCondition(), unsure, after,
                                           MDBuilder(block.getContext()).createUnlikelyBranchWeights());
  check->setDebugLoc(checked.check->getDebugLoc());
  builder.SetInsertPoint(unsure);
  builder.CreateCondBr(asks, one->check ? fails : after, one->check ? after : fails)
      ->setDebugLoc(checked.check->getDebugLoc());
  branch->eraseFromParent();
  for (const Way *way : {&*one, &*other})
    for (BasicBlock *each : way->blocks) {
      for (BasicBlock *next : successors(each))
        next->removePredecessor(each, /*KeepOneInputPHIs=*/true);
      each->getTerminator()->eraseFromParent();
      new UnreachableInst(each->getContext(), each);
      unused.push_back(each);
    }
  return true;
}

} // namespace

PreservedAnalyses FlatArms::run(Function &function, FunctionAnalysisManager &) {
  SmallVector<BasicBlock *> unused;
  bool any = false;
  for (bool changed = true; changed; any |= changed) {
    changed = false;
    for (BasicBlock &block : function)
      if (!pred_empty(&block) || &block == &function.getEntryBlock())
        changed |= flatten(block, unused);
  }
  DeleteDeadBlocks(unused);
  return any ? PreservedAnalyses::none() : PreservedAnalyses::all();
}

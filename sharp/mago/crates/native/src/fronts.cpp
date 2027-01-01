// Has code that divides several times ask for a zero once, before all of it, so LLVM makes vectors of the divisions.
//
// A division that fails ends the code it stands in, so the checks of several divisions split it into blocks, and LLVM
// makes vectors within one block alone. What the checks need is worked out before the first of them. Where none fails, the
// blocks run without a check, and else a copy of them that asks one by one, so it fails where it always did.

#include "loops.h"

#include "llvm/ADT/PostOrderIterator.h"
#include "llvm/Analysis/AliasAnalysis.h"
#include "llvm/Analysis/LoopInfo.h"
#include "llvm/Analysis/MemoryLocation.h"
#include "llvm/Analysis/ScalarEvolution.h"
#include "llvm/Analysis/ValueTracking.h"
#include "llvm/IR/Dominators.h"
#include "llvm/IR/IRBuilder.h"
#include "llvm/IR/IntrinsicInst.h"
#include "llvm/IR/MDBuilder.h"
#include "llvm/IR/PatternMatch.h"
#include "llvm/Transforms/InstCombine/InstCombine.h"
#include "llvm/Transforms/Scalar/DeadStoreElimination.h"
#include "llvm/Transforms/Scalar/EarlyCSE.h"
#include "llvm/Transforms/Scalar/GVN.h"
#include "llvm/Transforms/Scalar/LoopPassManager.h"
#include "llvm/Transforms/Scalar/LoopUnrollPass.h"
#include "llvm/Transforms/Scalar/SROA.h"
#include "llvm/Transforms/Scalar/SimplifyCFG.h"
#include "llvm/Transforms/Utils/Cloning.h"
#include "llvm/Transforms/Utils/LoopUtils.h"

using namespace llvm;
using namespace llvm::PatternMatch;

namespace {

// The most instructions that get a copy.
constexpr size_t Most = 1000;

// The block that follows where the number the block divides by is not zero, or null where it asks anything else.
BasicBlock *afterCheck(BasicBlock &block) {
  auto *branch = dyn_cast<CondBrInst>(block.getTerminator());
  CmpPredicate predicate;
  if (!branch || !match(branch->getCondition(), m_FCmp(predicate, m_Value(), m_AnyZeroFP())) ||
      predicate != FCmpInst::FCMP_OEQ)
    return nullptr;
  BasicBlock *after = branch->getSuccessor(1);
  return after->getSinglePredecessor() == &block && after != &block ? after : nullptr;
}

struct Checks {
  // The first asks, each other one but the last asks after it, and the last writes.
  SmallVector<BasicBlock *> blocks;
  SmallSetVector<Instruction *, 32> early;
  SmallVector<MemoryLocation> written;
  AAResults &aliases;
  DominatorTree &dominators;

  // Adds what the value needs of the later blocks, and says whether the first block can work it out.
  bool needs(Value *value, SmallSetVector<Instruction *, 32> &needed) {
    auto *instruction = dyn_cast<Instruction>(value);
    if (!instruction || early.contains(instruction) || needed.contains(instruction) ||
        !is_contained(drop_begin(blocks), instruction->getParent()))
      return true;
    if (isa<PHINode>(instruction) || instruction->mayWriteToMemory() ||
        !isSafeToSpeculativelyExecute(instruction, blocks[0]->getTerminator(), nullptr, &dominators))
      return false;
    if (auto *load = dyn_cast<LoadInst>(instruction)) {
      MemoryLocation read = MemoryLocation::get(load);
      if (!load->isSimple() || any_of(written, [&](const MemoryLocation &write) { return !aliases.isNoAlias(read, write); }))
        return false;
    } else if (instruction->mayReadFromMemory()) {
      return false;
    }
    for (Value *operand : instruction->operands())
      if (!needs(operand, needed))
        return false;
    needed.insert(instruction);
    return true;
  }

  // Takes the block, and says whether the first one can work out what it asks.
  bool take(BasicBlock &block) {
    blocks.push_back(&block);
    for (Instruction &instruction : block) {
      auto *store = dyn_cast<StoreInst>(&instruction);
      if (store && store->isSimple())
        written.push_back(MemoryLocation::get(store));
      else if (instruction.mayWriteToMemory() && !isa<NoAliasScopeDeclInst>(instruction))
        return false;
    }
    SmallSetVector<Instruction *, 32> needed;
    if (!afterCheck(block) || !needs(cast<CondBrInst>(block.getTerminator())->getCondition(), needed))
      return false;
    early.insert_range(needed);
    return true;
  }

  void split() {
    BasicBlock *first = blocks.front();
    Function &function = *first->getParent();
    auto *asks = cast<CondBrInst>(first->getTerminator());
    for (Instruction *instruction : early) {
      instruction->dropLocation();
      instruction->dropUBImplyingAttrsAndMetadata();
      instruction->moveBefore(asks->getIterator());
    }

    // One of the checks fails in the copy, so it never reaches the last block.
    ValueToValueMapTy copies;
    BasicBlock *failing = BasicBlock::Create(function.getContext(), first->getName() + ".fails", &function);
    SmallVector<BasicBlock *> copied{failing};
    asks->clone()->insertInto(failing, failing->end());
    for (BasicBlock *block : drop_end(drop_begin(blocks))) {
      BasicBlock *copy = CloneBasicBlock(block, copies, ".fails", &function);
      copies[block] = copy;
      copied.push_back(copy);
    }
    for (BasicBlock *copy : copied)
      for (Instruction &instruction : *copy)
        RemapInstruction(&instruction, copies, RF_IgnoreMissingLocals | RF_NoModuleLevelChanges);
    auto *fails = cast<CondBrInst>(copied.back()->getTerminator());
    UncondBrInst::Create(fails->getSuccessor(0), fails->getIterator());
    fails->eraseFromParent();

    IRBuilder<> builder(asks);
    Value *any = nullptr;
    for (auto [block, copy] : zip(blocks, copied)) {
      auto *check = cast<CondBrInst>(block->getTerminator());
      any = any ? builder.CreateLogicalOr(any, check->getCondition()) : check->getCondition();
      for (PHINode &phi : check->getSuccessor(0)->phis()) {
        Value *given = phi.getIncomingValueForBlock(block);
        Value *known = copies.lookup(given);
        phi.addIncoming(known ? known : given, copy);
        phi.removeIncomingValue(block);
      }
    }
    for (BasicBlock *block : drop_end(drop_begin(blocks))) {
      auto *check = cast<CondBrInst>(block->getTerminator());
      UncondBrInst::Create(check->getSuccessor(1), check->getIterator());
      check->eraseFromParent();
    }
    builder.CreateCondBr(any, failing, blocks[1], MDBuilder(function.getContext()).createUnlikelyBranchWeights());
    asks->eraseFromParent();
    dominators.recalculate(function);
  }
};

// Has the code of each loop that divides and takes few turns stand there once for each turn.
bool unrollShort(Function &function, FunctionAnalysisManager &analyses) {
  auto &loops = analyses.getResult<LoopAnalysis>(function);
  auto &counts = analyses.getResult<ScalarEvolutionAnalysis>(function);
  bool any = false;
  for (Loop *loop : loops.getLoopsInPreorder()) {
    SmallVector<BasicBlock *> exits;
    loop->getExitingBlocks(exits);
    unsigned turns = 0;
    for (BasicBlock *exit : exits)
      if (unsigned most = counts.getSmallConstantTripCount(loop, exit))
        turns = turns ? std::min(turns, most) : most;
    size_t size = 0;
    for (BasicBlock *block : loop->blocks())
      size += block->size();
    if (!turns || turns * size > Most || findStringMetadataForLoop(loop, "llvm.loop.unroll.full") || none_of(loop->blocks(), [](BasicBlock *block) { return afterCheck(*block); }))
      continue;
    addStringMetadataToLoop(loop, "llvm.loop.unroll.full", 1);
    any = true;
  }
  return any;
}

} // namespace

PreservedAnalyses EarlyChecks::run(Function &function, FunctionAnalysisManager &analyses) {
  if (none_of(function, afterCheck))
    return PreservedAnalyses::all();
  while (unrollShort(function, analyses)) {
    FunctionPassManager whole;
    whole.addPass(createFunctionToLoopPassAdaptor(LoopFullUnrollPass(/*OptLevel=*/3, /*OnlyWhenForced=*/true)));
    whole.addPass(SROAPass(SROAOptions::ModifyCFG));
    whole.addPass(EarlyCSEPass(/*UseMemorySSA=*/true));
    whole.addPass(InstCombinePass());
    whole.addPass(SimplifyCFGPass());
    whole.addPass(GVNPass(GVNOptions().setScalarPRE(false).setLoadPRE(false)));
    whole.run(function, analyses);
  }
  auto &dominators = analyses.getResult<DominatorTreeAnalysis>(function);
  SmallPtrSet<BasicBlock *, 16> taken;
  ReversePostOrderTraversal<Function *> order(&function);
  for (BasicBlock *first : order) {
    if (taken.contains(first) || !afterCheck(*first))
      continue;
    Checks checks{{first}, {}, {}, analyses.getResult<AAManager>(function), dominators};
    size_t size = 0;
    for (BasicBlock *next = afterCheck(*first); next; next = afterCheck(*next)) {
      size += next->size();
      if (size > Most || !checks.take(*next))
        break;
    }
    // The last block asks nothing, or something that the first one can't work out.
    if (size > Most || checks.blocks.size() < 3)
      continue;
    taken.insert_range(drop_end(checks.blocks));
    checks.split();
  }
  analyses.invalidate(function, PreservedAnalyses::none());
  FunctionPassManager after;
  after.addPass(DSEPass());
  after.addPass(InstCombinePass());
  after.addPass(SimplifyCFGPass());
  after.run(function, analyses);
  return PreservedAnalyses::none();
}

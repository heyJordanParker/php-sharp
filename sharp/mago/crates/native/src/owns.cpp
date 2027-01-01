// Finds the lists in lists that an innermost loop reads and writes once, before the loop.
//
// A loop over the columns of `table[row][column]` finds the row again on each turn. LLVM leaves that in the loop, since the
// row is there only where a check before it passed. A write also copies the table and the row first where another holder
// reads them, so each turn asks that, and both may be other lists from then on. Yet nothing in the loop shares a list or
// makes it shorter, so what is so as the loop starts stays so. The code before the loop follows each such list from there,
// and where every row is there and no other holder reads one that is written, a copy of the loop runs that checks none of
// it, and has each row and its length in a register. Else the loop runs as written.

#include "loops.h"

#include "llvm/Analysis/AliasAnalysis.h"
#include "llvm/Analysis/AssumptionCache.h"
#include "llvm/Analysis/LoopInfo.h"
#include "llvm/Analysis/ValueTracking.h"
#include "llvm/IR/Dominators.h"
#include "llvm/IR/IRBuilder.h"
#include "llvm/IR/IntrinsicInst.h"
#include "llvm/IR/MDBuilder.h"
#include "llvm/Transforms/Utils/BasicBlockUtils.h"
#include "llvm/Transforms/Utils/Cloning.h"
#include "llvm/Transforms/Utils/LoopSimplify.h"
#include "llvm/Transforms/Utils/LoopUtils.h"

using namespace llvm;

namespace {

// The most instructions of a loop that is worth a second copy.
constexpr unsigned Largest = 400;

constexpr char Done[] = "sharp.loop.owned";

// A question whether another holder reads a list, which the code goes on after where none does.
struct Question {
  CondBrInst *branch;
  ICmpInst *asks;
  LoadInst *count;
  // The side that copies the list first.
  BasicBlock *copies;
};

// What the values of a loop are on each of its turns, as the code before it works them out.
class Before {
public:
  Before(Loop &loop, AAResults &aliases, const SmallPtrSetImpl<BasicBlock *> &copying, BasicBlock *otherwise)
      : loop(loop), aliases(aliases), copying(copying), otherwise(otherwise), builder(loop.getHeader()->getContext()) {
    for (BasicBlock *block : loop.blocks())
      if (!copying.contains(block))
        for (Instruction &instruction : *block)
          if (instruction.mayWriteToMemory())
            writes.push_back(&instruction);
  }

  DenseMap<Value *, Value *> known;

  // As `find`, and forgets all it came to where the answer is no.
  template <typename Sought> bool tries(const Sought &sought) {
    DenseMap<Value *, Value *> before = known;
    bool found = find(sought);
    if (!found)
      known = std::move(before);
    return found;
  }

  // Whether the loop goes on past the branch on every turn or on none, which the code before the loop then asks for.
  bool find(CondBrInst *branch) {
    auto *asks = dyn_cast<ICmpInst>(branch->getCondition());
    if (!asks || !find(asks->getOperand(0)) || !find(asks->getOperand(1)))
      return false;
    if (writing()) {
      Value *now = builder.CreateICmp(asks->getPredicate(), known.lookup(asks->getOperand(0)),
                                      known.lookup(asks->getOperand(1)));
      wants(loop.contains(branch->getSuccessor(0)) ? now : builder.CreateNot(now));
    }
    return true;
  }

  // Whether `value` is the same on every turn and can be worked out before the first. Once `write` was called, it is, and
  // `known` has it.
  bool find(Value *value) {
    if (loop.isLoopInvariant(value)) {
      known[value] = value;
      return true;
    }
    if (known.contains(value))
      return true;
    auto *instruction = cast<Instruction>(value);
    if (auto *phi = dyn_cast<PHINode>(instruction))
      return merged(*phi);
    if (auto *load = dyn_cast<LoadInst>(instruction))
      return stays(*load) && read(*load);
    if (!isa<GetElementPtrInst>(instruction) && !isa<ZExtInst>(instruction) && !isa<SExtInst>(instruction))
      return false;
    if (!all_of(instruction->operands(), [&](Value *operand) { return find(operand); }))
      return false;
    if (writing()) {
      Instruction *copy = instruction->clone();
      for (Use &operand : copy->operands())
        operand.set(known.lookup(operand.get()));
      known[value] = builder.Insert(copy);
    } else {
      known[value] = value;
    }
    return true;
  }

  // Whether the question has one answer on every turn, which the code before the loop then asks for.
  bool find(const Question &question) {
    if (!stays(*question.count) || !find(question.count->getPointerOperand()))
      return false;
    if (writing()) {
      Value *list = known.lookup(question.count->getPointerOperand());
      isThere(list);
      auto *count = builder.CreateAlignedLoad(question.count->getType(), list, question.count->getAlign());
      count->copyMetadata(*question.count, {LLVMContext::MD_tbaa, LLVMContext::MD_range});
      Instruction *asks = question.asks->clone();
      asks->replaceUsesOfWith(question.count, count);
      builder.Insert(asks);
      bool copiesWhere = question.branch->getSuccessor(0) == question.copies;
      wants(copiesWhere ? builder.CreateNot(asks) : asks);
    }
    return true;
  }

  // Has the finds from here on write their code, from the end of `start` on.
  void write(BasicBlock &start) {
    known.clear();
    builder.SetInsertPoint(&start);
  }

  // The block that runs once all holds that was asked.
  BasicBlock *end() { return builder.GetInsertBlock(); }

private:
  Loop &loop;
  AAResults &aliases;
  const SmallPtrSetImpl<BasicBlock *> &copying;
  BasicBlock *otherwise;
  IRBuilder<> builder;
  SmallVector<Instruction *> writes;

  bool writing() const { return builder.GetInsertBlock(); }

  void wants(Value *condition) {
    BasicBlock *now = builder.GetInsertBlock();
    auto *next = BasicBlock::Create(now->getContext(), "owns", now->getParent(), otherwise);
    builder.CreateCondBr(condition, next, otherwise, MDBuilder(now->getContext()).createLikelyBranchWeights());
    builder.SetInsertPoint(next);
  }

  void isThere(Value *object) {
    if (!isKnownNonZero(object, SimplifyQuery(builder.GetInsertBlock()->getDataLayout())))
      wants(builder.CreateIsNotNull(object));
  }

  // Whether no write of the loop changes what the load reads.
  bool stays(LoadInst &load) {
    return load.isSimple() && none_of(writes, [&](Instruction *write) {
             return isModSet(aliases.getModRefInfo(write, MemoryLocation::get(&load)));
           });
  }

  // A value that comes from several ways is the same on each, or the code before the loop says that it is not.
  bool merged(PHINode &phi) {
    bool turns = phi.getParent() == loop.getHeader();
    if (turns) {
      Value *first = phi.getIncomingValueForBlock(loop.getLoopPreheader());
      known[&phi] = first;
    }
    for (unsigned at = 0, end = phi.getNumIncomingValues(); at < end; at++) {
      Value *value = phi.getIncomingValue(at);
      if (!loop.contains(phi.getIncomingBlock(at)) || copying.contains(phi.getIncomingBlock(at)))
        continue;
      // A value that each turn works out from the one before it is another on each.
      if (turns && !isa<PHINode>(value) && !isa<LoadInst>(value) && !loop.isLoopInvariant(value))
        return false;
      if (!find(value))
        return false;
      if (!writing()) {
        known.try_emplace(&phi, value);
        continue;
      }
      Value *held = known.lookup(value);
      auto [found, isNew] = known.try_emplace(&phi, held);
      if (!isNew && found->second != held)
        wants(builder.CreateICmpEQ(found->second, held));
    }
    return known.contains(&phi);
  }

  // Reads a place of an object, or an element of a list, where there is one.
  bool read(LoadInst &load) {
    Value *place = load.getPointerOperand();
    if (isOfEach(load)) {
      APInt offset(64, 0);
      Value *object = place->stripAndAccumulateConstantOffsets(load.getDataLayout(), offset, true);
      if (!find(object))
        return false;
      if (!writing()) {
        known[&load] = &load;
        return true;
      }
      Value *held = known.lookup(object);
      isThere(held);
      place = offset.isZero() ? held : builder.CreateInBoundsGEP(builder.getInt8Ty(), held, builder.getInt(offset));
      known[&load] = take(load, place);
      return true;
    }
    auto *element = dyn_cast<GetElementPtrInst>(place);
    if (!element || element->getNumIndices() != 1 || !element->getOperand(1)->getType()->isIntegerTy(64) ||
        load.getDataLayout().getTypeStoreSize(load.getType()) !=
            load.getDataLayout().getTypeAllocSize(element->getSourceElementType()))
      return false;
    SmallPtrSet<Value *, 8> seen;
    Value *list = listOf(element->getPointerOperand(), seen);
    Value *index = element->getOperand(1);
    if (!list || !find(list) || !find(index))
      return false;
    if (!writing()) {
      known[&load] = &load;
      return true;
    }
    Value *held = known.lookup(list), *at = known.lookup(index);
    isThere(held);
    auto header = [&](Type *type, uint64_t offset) {
      return builder.CreateAlignedLoad(type, builder.CreateConstInBoundsGEP1_64(builder.getInt8Ty(), held, offset),
                                       Align(8));
    };
    wants(builder.CreateICmpULT(at, header(builder.getInt64Ty(), ListLength)));
    Value *start = header(builder.getPtrTy(), ListStart);
    known[&load] = take(load, builder.CreateInBoundsGEP(element->getSourceElementType(), start, at));
    return true;
  }

  Value *take(LoadInst &load, Value *place) {
    auto *read = builder.CreateAlignedLoad(load.getType(), place, load.getAlign());
    read->copyMetadata(load, {LLVMContext::MD_tbaa, LLVMContext::MD_range});
    return read;
  }

  // The list whose elements start at `start`.
  Value *listOf(Value *start, SmallPtrSetImpl<Value *> &seen) {
    if (!seen.insert(start).second)
      return nullptr;
    if (auto *load = dyn_cast<LoadInst>(start)) {
      APInt offset(64, 0);
      Value *list = load->getPointerOperand()->stripAndAccumulateConstantOffsets(load->getDataLayout(), offset, true);
      return isOfEach(*load) && offset == ListStart ? list : nullptr;
    }
    if (auto *phi = dyn_cast<PHINode>(start); phi && loop.contains(phi))
      for (unsigned at = 0, end = phi->getNumIncomingValues(); at < end; at++)
        if (loop.contains(phi->getIncomingBlock(at)) && !copying.contains(phi->getIncomingBlock(at)))
          if (Value *list = listOf(phi->getIncomingValue(at), seen))
            return list;
    return nullptr;
  }
};

bool isOwning(const CallBase &call) {
  const Function *called = call.getCalledFunction();
  return called && called->getName().starts_with("sharp_list_own");
}

bool split(Loop &loop, DominatorTree &dominators, LoopInfo &loops, AAResults &aliases) {
  unsigned size = 0;
  SmallVector<Question> questions;
  SmallPtrSet<BasicBlock *, 4> copying;
  for (BasicBlock *block : loop.blocks()) {
    size += block->size();
    for (Instruction &instruction : *block) {
      if (isa<IndirectBrInst, SwitchInst, CallBrInst>(&instruction) ||
          (!instruction.isTerminator() && instruction.getType()->isTokenTy()))
        return false;
      auto *call = dyn_cast<CallBase>(&instruction);
      if (!call || isa<IntrinsicInst>(call))
        continue;
      BasicBlock *before = block->getSinglePredecessor();
      auto *branch = before ? dyn_cast<CondBrInst>(before->getTerminator()) : nullptr;
      auto *asks = branch ? dyn_cast<ICmpInst>(branch->getCondition()) : nullptr;
      auto *count = asks ? dyn_cast<LoadInst>(asks->getOperand(0)) : nullptr;
      if (!isOwning(*call) || !copying.insert(block).second || !count || !isa<ConstantInt>(asks->getOperand(1)) ||
          count->getPointerOperand() != call->getArgOperand(0) || !loop.contains(before) ||
          !block->getSingleSuccessor() || branch->getSuccessor(0) == branch->getSuccessor(1))
        return false;
      questions.push_back({branch, asks, count, block});
    }
  }
  if (size > Largest)
    return false;
  BasicBlock *check = loop.getLoopPreheader();
  // The elements every turn reads, and the checks it passes, that are the same each time.
  SmallVector<LoadInst *> elements;
  SmallVector<CondBrInst *> checks;
  {
    Before looks(loop, aliases, copying, nullptr);
    if (!all_of(questions, [&](const Question &question) { return looks.find(question); }))
      return false;
    for (BasicBlock *block : loop.blocks()) {
      if (!dominators.dominates(block, loop.getLoopLatch()))
        continue;
      for (Instruction &instruction : *block)
        if (auto *load = dyn_cast<LoadInst>(&instruction))
          if (!looks.known.contains(load) && looks.tries<Value *>(load))
            elements.push_back(load);
      auto *branch = dyn_cast<CondBrInst>(block->getTerminator());
      if (branch && loop.contains(branch->getSuccessor(0)) != loop.contains(branch->getSuccessor(1)) &&
          looks.tries(branch))
        checks.push_back(branch);
    }
    if (questions.empty() && none_of(elements, [](LoadInst *load) { return !isOfEach(*load); }))
      return false;
  }

  formLCSSARecursively(loop, dominators, &loops, nullptr);
  BasicBlock *start = SplitBlock(check, check->getTerminator(), &dominators, &loops, nullptr, "shared");
  ValueToValueMapTy copies;
  SmallVector<BasicBlock *> blocks;
  Loop *copy = cloneLoopWithPreheader(start, check, &loop, copies, ".owned", &loops, &dominators, blocks);
  remapInstructionsInBlocks(blocks, copies);
  SmallVector<BasicBlock *> exits;
  loop.getUniqueExitBlocks(exits);
  auto in = [&](Value *value) -> Value * {
    auto found = copies.find(value);
    return found == copies.end() ? value : cast<Value>(found->second);
  };
  for (BasicBlock *exit : exits)
    for (PHINode &phi : exit->phis())
      for (unsigned at = 0, end = phi.getNumIncomingValues(); at < end; at++)
        if (loop.contains(phi.getIncomingBlock(at)))
          phi.addIncoming(in(phi.getIncomingValue(at)), cast<BasicBlock>(in(phi.getIncomingBlock(at))));

  check->getTerminator()->eraseFromParent();
  Before finds(loop, aliases, copying, start);
  finds.write(*check);
  for (const Question &question : questions)
    finds.find(question);
  for (LoadInst *load : elements)
    finds.find(load);
  for (CondBrInst *check : checks)
    finds.find(check);
  UncondBrInst::Create(copy->getLoopPreheader(), finds.end());
  for (const Question &question : questions) {
    auto *branch = cast<CondBrInst>(in(question.branch));
    bool copiesWhere = question.branch->getSuccessor(0) == question.copies;
    branch->setCondition(ConstantInt::getBool(branch->getContext(), !copiesWhere));
  }
  for (CondBrInst *check : checks) {
    bool stays = loop.contains(check->getSuccessor(0));
    cast<CondBrInst>(in(check))->setCondition(ConstantInt::getBool(check->getContext(), stays));
  }
  for (auto [value, held] : finds.known)
    if (auto *instruction = dyn_cast<Instruction>(value); instruction && loop.contains(instruction))
      in(value)->replaceAllUsesWith(held);
  addStringMetadataToLoop(&loop, Done, 1);
  addStringMetadataToLoop(copy, Done, 1);
  return true;
}

} // namespace

PreservedAnalyses OwnedLoops::run(Function &function, FunctionAnalysisManager &analyses) {
  bool changed = false;
  for (bool again = true; again;) {
    again = false;
    auto &loops = analyses.getResult<LoopAnalysis>(function);
    auto &dominators = analyses.getResult<DominatorTreeAnalysis>(function);
    auto &assumptions = analyses.getResult<AssumptionAnalysis>(function);
    auto &aliases = analyses.getResult<AAManager>(function);
    for (Loop *loop : loops.getLoopsInPreorder()) {
      if (!loop->isInnermost() || findOptionMDForLoop(loop, Done))
        continue;
      changed |= simplifyLoop(loop, &dominators, &loops, nullptr, &assumptions, nullptr, /*PreserveLCSSA=*/false);
      if (loop->isLoopSimplifyForm() && split(*loop, dominators, loops, aliases)) {
        changed = again = true;
        break;
      }
    }
    if (changed)
      analyses.invalidate(function, PreservedAnalyses::none());
  }
  return changed ? PreservedAnalyses::none() : PreservedAnalyses::all();
}

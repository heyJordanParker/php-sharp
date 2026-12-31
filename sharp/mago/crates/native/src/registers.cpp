// Keeps a field that a loop reads or writes in a register while the loop runs.
//
// LLVM does so only where the loop can't leave before the first write, as it takes a write nobody asked for to be seen by
// another thread, or to hit memory that nobody may write. Almost each loop of a program can leave early, at a check that
// throws. No thread sees another's object change, and an object with a field that code writes is in memory of its own. So
// here the field is read once before the loop, and written once at each way out of it.

#include "loops.h"

#include "llvm/Analysis/AliasAnalysis.h"
#include "llvm/Analysis/AssumptionCache.h"
#include "llvm/Analysis/LoopInfo.h"
#include "llvm/Analysis/MemoryLocation.h"
#include "llvm/IR/Dominators.h"
#include "llvm/IR/IRBuilder.h"
#include "llvm/Transforms/Utils/LoopSimplify.h"
#include "llvm/Transforms/Utils/SSAUpdater.h"

using namespace llvm;

namespace {

// What the access is of, as `memory.rs` says of each, or nothing.
StringRef kindOf(const Instruction &access) {
  auto *tag = access.getMetadata(LLVMContext::MD_tbaa);
  auto *kind = tag && tag->getNumOperands() > 1 ? dyn_cast<MDNode>(tag->getOperand(1)) : nullptr;
  auto *name = kind && kind->getNumOperands() ? dyn_cast<MDString>(kind->getOperand(0)) : nullptr;
  return name ? name->getString() : StringRef();
}

// Whether each object of the access's kind has the place, so it is there to read wherever the object is.
bool isOfEach(const Instruction &access) {
  StringRef kind = kindOf(access);
  return kind.starts_with("field ") || is_contained({"start", "length", "capacity", "word"}, kind);
}

const Value *pointerOf(const Instruction &access) {
  return isa<LoadInst, StoreInst>(access) ? getLoadStorePointerOperand(&access) : nullptr;
}

// Moves the accesses to a register, which each way out of the loop writes back.
class Field : public LoadAndStorePromoter {
  Value *place;
  ArrayRef<BasicBlock *> exits;
  Align align;
  AAMDNodes tags;
  DebugLoc where;

public:
  Field(ArrayRef<const Instruction *> accesses, SSAUpdater &values, Value *place, ArrayRef<BasicBlock *> exits, Align align,
        AAMDNodes tags, DebugLoc where)
      : LoadAndStorePromoter(accesses, values), place(place), exits(exits), align(align), tags(tags), where(where) {}

  void doExtraRewritesBeforeFinalDeletion() override {
    for (BasicBlock *exit : exits) {
      Value *last = SSA.GetValueInMiddleOfBlock(exit);
      auto *write = new StoreInst(last, place, /*isVolatile=*/false, align, exit->getFirstInsertionPt());
      write->setAAMetadata(tags);
      write->setDebugLoc(where);
    }
  }
};

// Whether some code reads or writes the object that the place is in, before the loop or at the start of its first turn. So
// the place is there to read, also where no turn of the loop comes to it.
bool isThere(const Value *place, const Loop &loop, const DominatorTree &dominators) {
  const DataLayout &layout = loop.getHeader()->getDataLayout();
  auto objectOf = [&](const Value *pointer) {
    APInt offset(layout.getIndexTypeSizeInBits(pointer->getType()), 0);
    return pointer->stripAndAccumulateConstantOffsets(layout, offset, /*AllowNonInbounds=*/true);
  };
  const Value *object = objectOf(place);
  if (isa<Constant>(object))
    return isa<GlobalVariable>(object);
  const Instruction *end = loop.getLoopPreheader()->getTerminator();
  SmallVector<const Value *, 8> pending{object};
  SmallPtrSet<const Value *, 8> seen;
  while (!pending.empty()) {
    const Value *next = pending.pop_back_val();
    for (const User *user : next->users()) {
      auto *used = dyn_cast<Instruction>(user);
      if (!used || !seen.insert(used).second)
        continue;
      if (isa<GetElementPtrInst>(used)) {
        if (objectOf(used) == object)
          pending.push_back(used);
      } else if (const Value *pointer = pointerOf(*used); pointer == next) {
        if (used->getParent() == loop.getHeader() || dominators.dominates(used, end))
          return true;
      }
    }
  }
  return false;
}

// Moves one place that the loop reads or writes to a register, and says whether there was one.
bool keep(Loop &loop, DominatorTree &dominators, AAResults &aliases) {
  SmallVector<Instruction *> touches;
  SmallSetVector<Value *, 8> places;
  for (BasicBlock *block : loop.blocks())
    for (Instruction &instruction : *block) {
      if (!instruction.mayReadOrWriteMemory())
        continue;
      touches.push_back(&instruction);
      const Value *place = pointerOf(instruction);
      if (place && isOfEach(instruction) && loop.isLoopInvariant(place) &&
          dominators.dominates(block, loop.getLoopLatch()))
        places.insert(const_cast<Value *>(place));
    }
  if (places.empty())
    return false;
  SmallVector<BasicBlock *> exits;
  loop.getUniqueExitBlocks(exits);
  for (BasicBlock *exit : exits)
    if (exit->isEHPad() || exit->getFirstInsertionPt() == exit->end())
      return false;
  for (Value *place : places) {
    SmallVector<Instruction *> accesses;
    Type *kind = nullptr;
    Align align;
    AAMDNodes tags;
    DebugLoc where;
    bool isAlone = true, isWritten = false;
    for (Instruction *touch : touches) {
      if (pointerOf(*touch) != place)
        continue;
      bool isPlain = isa<LoadInst>(touch) ? cast<LoadInst>(touch)->isSimple() : cast<StoreInst>(touch)->isSimple();
      Type *held = getLoadStoreType(touch);
      isAlone &= isPlain && (!kind || kind == held);
      align = kind ? std::min(align, getLoadStoreAlignment(touch)) : getLoadStoreAlignment(touch);
      tags = kind ? tags.merge(touch->getAAMetadata()) : touch->getAAMetadata();
      kind = held;
      if (isa<StoreInst>(touch)) {
        where = touch->getDebugLoc();
        isWritten = true;
        isAlone &= kindOf(*touch).starts_with("field ");
      }
      accesses.push_back(touch);
    }
    BatchAAResults batch(aliases);
    MemoryLocation location(place, MemoryLocation::get(accesses.front()).Size, tags);
    for (Instruction *touch : touches) {
      if (!isAlone || pointerOf(*touch) == place)
        continue;
      ModRefInfo effect = batch.getModRefInfo(touch, location);
      isAlone = !(isWritten ? isModOrRefSet(effect) : isModSet(effect));
    }
    if (!isAlone || !isThere(place, loop, dominators))
      continue;
    SmallVector<PHINode *> made;
    SSAUpdater values(&made);
    ArrayRef<BasicBlock *> written = exits;
    Field field({accesses.begin(), accesses.end()}, values, place, isWritten ? written : ArrayRef<BasicBlock *>(), align,
                tags, where);
    auto *first = new LoadInst(kind, place, "kept", /*isVolatile=*/false, align,
                               loop.getLoopPreheader()->getTerminator()->getIterator());
    first->setAAMetadata(tags);
    values.AddAvailableValue(loop.getLoopPreheader(), first);
    field.run(accesses);
    if (first->use_empty())
      first->eraseFromParent();
    return true;
  }
  return false;
}

} // namespace

PreservedAnalyses KeptFields::run(Function &function, FunctionAnalysisManager &analyses) {
  auto &loops = analyses.getResult<LoopAnalysis>(function);
  if (loops.empty())
    return PreservedAnalyses::all();
  auto &dominators = analyses.getResult<DominatorTreeAnalysis>(function);
  auto &assumptions = analyses.getResult<AssumptionAnalysis>(function);
  auto &aliases = analyses.getResult<AAManager>(function);
  bool changed = false;
  for (Loop *loop : loops)
    changed |= simplifyLoop(loop, &dominators, &loops, nullptr, &assumptions, nullptr, /*PreserveLCSSA=*/false);
  // A field that a loop writes no more is written by the loop around it.
  SmallVector<Loop *, 4> inside = loops.getLoopsInPreorder();
  for (Loop *loop : reverse(inside))
    if (loop->isLoopSimplifyForm())
      while (keep(*loop, dominators, aliases))
        changed = true;
  return changed ? PreservedAnalyses::none() : PreservedAnalyses::all();
}

// Has a read of a field take the value that the code before it wrote or read there, on each way to it.
//
// LLVM's GVN does so where at most one way needs a read of its own, and gives up where the object is another one on one
// of the ways, as a list is that moves once it is full. So a loop that adds to a list and takes from it reads the list's
// length back from memory each time, and waits for the write before. Here each way is followed back with the object it
// comes with, to what wrote or read the field, to a call that may have changed it, or to where the object comes from. The
// field is read there instead, where that runs less often.

#include "loops.h"

#include "llvm/ADT/DenseMap.h"
#include "llvm/ADT/MapVector.h"
#include "llvm/Analysis/AliasAnalysis.h"
#include "llvm/Analysis/AssumptionCache.h"
#include "llvm/Analysis/BlockFrequencyInfo.h"
#include "llvm/Analysis/LoopInfo.h"
#include "llvm/Analysis/MemoryLocation.h"
#include "llvm/Analysis/ValueTracking.h"
#include "llvm/IR/Dominators.h"

using namespace llvm;

namespace {

// The most memory accesses that one read is followed back over, and the most blocks.
constexpr unsigned MostSteps = 400, MostStarts = 200;

// The field of an object as a block starts.
using Start = std::pair<Value *, BasicBlock *>;

// What gives the field of an object: a value that is there, what gives it as a block starts, or a read that has to be
// made before an instruction.
struct Given {
  Value *value = nullptr;
  std::optional<Start> start;
  std::pair<Instruction *, Value *> read;
};

class Forwarder {
  LoadInst &load;
  const DataLayout &layout;
  DominatorTree &dominators;
  AssumptionCache &assumptions;
  BlockFrequencyInfo &frequencies;
  BatchAAResults aliases;
  std::pair<Value *, int64_t> place;
  AAMDNodes tags;
  unsigned steps = 0;
  MapVector<Start, SmallVector<std::pair<BasicBlock *, Given>, 2>> starts;

  std::pair<Value *, int64_t> placeOf(Value *pointer) const {
    APInt offset(layout.getIndexTypeSizeInBits(pointer->getType()), 0);
    Value *object = pointer->stripAndAccumulateConstantOffsets(layout, offset, /*AllowNonInbounds=*/true);
    return {object, offset.getSExtValue()};
  }

  // A read of the field before the instruction, if the object is there.
  std::optional<Given> readBefore(Value *object, Instruction *at) const {
    if (at && isKnownNonZero(object, SimplifyQuery(layout, &dominators, &assumptions, at)))
      return Given{nullptr, std::nullopt, {at, object}};
    return std::nullopt;
  }

  // What gives the field of the object before `end`.
  std::optional<Given> before(Value *object, BasicBlock *block, BasicBlock::iterator end) {
    for (auto at = end; at != block->begin();) {
      Instruction &instruction = *--at;
      if (isa<PHINode>(instruction))
        break;
      if (&instruction == object)
        return readBefore(object, instruction.getNextNode());
      if (!instruction.mayReadOrWriteMemory())
        continue;
      if (++steps > MostSteps)
        return std::nullopt;
      if (Value *pointer = const_cast<Value *>(getLoadStorePointerOperand(&instruction));
          pointer && getLoadStoreType(&instruction) == load.getType() && placeOf(pointer) == std::pair(object, place.second)) {
        auto *store = dyn_cast<StoreInst>(&instruction);
        return Given{store ? store->getValueOperand() : &instruction, std::nullopt, {}};
      }
      if (instruction.mayWriteToMemory() &&
          isModSet(aliases.getModRefInfo(&instruction, MemoryLocation(object, LocationSize::afterPointer(), tags))))
        return readBefore(object, instruction.getNextNode());
    }
    if (block->isEntryBlock())
      return readBefore(object, &*block->getFirstInsertionPt());
    starts.try_emplace({object, block});
    return Given{nullptr, Start(object, block), {}};
  }

  // Follows each way to the read back, and says whether each ends.
  bool follow() {
    for (size_t at = 0; at < starts.size(); ++at) {
      auto [object, block] = starts.begin()[at].first;
      auto *phi = dyn_cast<PHINode>(object);
      SmallVector<std::pair<BasicBlock *, Given>, 2> from;
      for (BasicBlock *before : predecessors(block)) {
        bool isOther = phi && phi->getParent() == block;
        if (!dominators.isReachableFromEntry(before) || starts.size() > MostStarts)
          return false;
        auto given = this->before(isOther ? phi->getIncomingValueForBlock(before) : object, before, before->end());
        if (!given)
          return false;
        from.emplace_back(before, *given);
      }
      starts.begin()[at].second = std::move(from);
    }
    return true;
  }

  Value *make(const Given &given, DenseMap<Start, PHINode *> &phis,
              DenseMap<std::pair<Instruction *, Value *>, LoadInst *> &reads) {
    if (given.value)
      return given.value;
    if (given.start)
      return phis.lookup(*given.start);
    LoadInst *&read = reads[given.read];
    if (!read) {
      auto [at, object] = given.read;
      Type *byte = Type::getInt8Ty(load.getContext());
      Value *offset = ConstantInt::get(layout.getIndexType(object->getType()), place.second);
      auto *pointer = GetElementPtrInst::CreateInBounds(byte, object, offset, "", at->getIterator());
      read = new LoadInst(load.getType(), pointer, "forwarded", /*isVolatile=*/false, load.getAlign(), at->getIterator());
      read->setAAMetadata(tags);
      read->setDebugLoc(load.getDebugLoc());
    }
    return read;
  }

public:
  Forwarder(LoadInst &load, DominatorTree &dominators, AssumptionCache &assumptions, BlockFrequencyInfo &frequencies,
            AAResults &aliases)
      : load(load), layout(load.getDataLayout()), dominators(dominators), assumptions(assumptions),
        frequencies(frequencies), aliases(aliases), place(placeOf(load.getPointerOperand())) {
    // What a field may overlap with holds wherever it is read, and what else is said of this read only here.
    tags.TBAA = load.getAAMetadata().TBAA;
  }

  // Has the read take what the ways to it give, where that takes less reads, and says whether it does.
  bool run() {
    if (isa<Constant>(place.first) && !isa<GlobalVariable>(place.first))
      return false;
    auto given = before(place.first, load.getParent(), load.getIterator());
    if (!given || !given->start || !follow())
      return false;
    SmallSetVector<std::pair<Instruction *, Value *>, 8> made;
    for (auto &[start, from] : starts)
      for (auto &[block, one] : from)
        if (one.read.first)
          made.insert(one.read);
    BlockFrequency costs;
    for (auto &[at, object] : made)
      costs += frequencies.getBlockFreq(at->getParent());
    if (costs.getFrequency() > frequencies.getBlockFreq(load.getParent()).getFrequency() / 2)
      return false;
    DenseMap<Start, PHINode *> phis;
    DenseMap<std::pair<Instruction *, Value *>, LoadInst *> reads;
    SmallVector<PHINode *> held;
    for (auto &[start, from] : starts) {
      held.push_back(PHINode::Create(load.getType(), from.size(), "", start.second->begin()));
      phis[start] = held.back();
    }
    for (auto &[start, from] : starts)
      for (auto &[block, one] : from)
        phis[start]->addIncoming(make(one, phis, reads), block);
    Value *value = phis[*given->start];
    // The read itself may give its own value on a way around a loop.
    load.replaceAllUsesWith(value);
    load.eraseFromParent();
    for (bool changed = true; changed;) {
      changed = false;
      for (PHINode *&phi : held)
        if (Value *same = phi ? phi->hasConstantValue() : nullptr) {
          phi->replaceAllUsesWith(same);
          phi->eraseFromParent();
          phi = nullptr;
          changed = true;
        }
    }
    return true;
  }
};

} // namespace

PreservedAnalyses ForwardedReads::run(Function &function, FunctionAnalysisManager &analyses) {
  auto &loops = analyses.getResult<LoopAnalysis>(function);
  if (loops.empty())
    return PreservedAnalyses::all();
  auto &dominators = analyses.getResult<DominatorTreeAnalysis>(function);
  auto &assumptions = analyses.getResult<AssumptionAnalysis>(function);
  auto &frequencies = analyses.getResult<BlockFrequencyAnalysis>(function);
  auto &aliases = analyses.getResult<AAManager>(function);
  SmallVector<LoadInst *> reads;
  for (BasicBlock &block : function)
    if (loops.getLoopFor(&block))
      for (Instruction &instruction : block)
        if (auto *load = dyn_cast<LoadInst>(&instruction); load && load->isSimple() && isOfEach(*load))
          reads.push_back(load);
  bool changed = false;
  for (LoadInst *load : reads)
    changed |= Forwarder(*load, dominators, assumptions, frequencies, aliases).run();
  if (!changed)
    return PreservedAnalyses::all();
  PreservedAnalyses preserved;
  preserved.preserveSet<CFGAnalyses>();
  return preserved;
}

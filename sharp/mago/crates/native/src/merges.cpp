// Merges the phis that always hold the same value.
//
// LLVM's GVN makes phis of its own for each read that it takes a value for, so a pointer that a loop may change gets one
// for each place that reads it. Each holds the same pointer, yet a phi that goes around a loop shows that only once all
// of them are looked at together. So those of a block count as the same until what comes in tells them apart, as in the
// partitions of Alpern, Wegman and Zadeck (1988).

#include "loops.h"

#include "llvm/ADT/DenseMap.h"
#include "llvm/IR/Instructions.h"

#include <map>

using namespace llvm;

PreservedAnalyses MergedPhis::run(Function &function, FunctionAnalysisManager &) {
  SmallVector<PHINode *> phis;
  DenseMap<const Value *, unsigned> classes;
  std::map<std::pair<const BasicBlock *, Type *>, unsigned> kinds;
  unsigned count = 0;
  for (BasicBlock &block : function)
    for (PHINode &phi : block.phis()) {
      auto [kind, added] = kinds.try_emplace({&block, phi.getType()}, count);
      count += added;
      classes[&phi] = kind->second;
      phis.push_back(&phi);
    }
  if (phis.size() == count)
    return PreservedAnalyses::all();
  while (true) {
    // What a phi is: its class, and the class or the value that comes in from each block, in the order of the first
    // phi's blocks.
    std::map<std::vector<std::pair<const void *, unsigned>>, unsigned> found;
    DenseMap<const Value *, unsigned> next;
    for (PHINode *phi : phis) {
      std::vector<std::pair<const void *, unsigned>> is{{nullptr, classes[phi]}};
      const PHINode *first = &*phi->getParent()->phis().begin();
      for (const BasicBlock *from : first->blocks()) {
        const Value *value = phi->getIncomingValueForBlock(from);
        auto known = classes.find(value);
        is.push_back(known == classes.end() ? std::pair<const void *, unsigned>(value, 0)
                                            : std::pair<const void *, unsigned>(nullptr, known->second));
      }
      next[phi] = found.try_emplace(std::move(is), found.size()).first->second;
    }
    bool stays = found.size() == count;
    count = found.size();
    classes = std::move(next);
    if (stays)
      break;
  }
  if (phis.size() == count)
    return PreservedAnalyses::all();
  DenseMap<unsigned, PHINode *> kept;
  for (PHINode *phi : phis)
    if (PHINode *same = kept.try_emplace(classes[phi], phi).first->second; same != phi) {
      phi->replaceAllUsesWith(same);
      phi->eraseFromParent();
    }
  PreservedAnalyses preserved;
  preserved.preserveSet<CFGAnalyses>();
  return preserved;
}

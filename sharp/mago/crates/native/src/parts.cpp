// Has the fields of a value that several ways lead to come from these ways one by one.
//
// An object that is its fields goes through a branch as one value, and what reads a field of it after the branch takes
// it out of that value again. LLVM sees nothing through such a value: it finds no field equal on every way, and calculates
// with no two fields at once. So each field gets a phi or a select of its own.

#include "loops.h"

#include "llvm/ADT/DenseMap.h"
#include "llvm/ADT/SmallVector.h"
#include "llvm/IR/IRBuilder.h"
#include "llvm/IR/InstIterator.h"
#include "llvm/IR/Instructions.h"

using namespace llvm;

namespace {

class Splitter {
  // The fields of each value that is split.
  DenseMap<Value *, SmallVector<Value *, 4>> parts;
  // The fields that were taken out of others.
  DenseMap<std::pair<Value *, unsigned>, Value *> taken;

  Value *partOf(Value *whole, unsigned field) {
    while (auto *insert = dyn_cast<InsertValueInst>(whole)) {
      if (insert->getIndices()[0] != field)
        whole = insert->getAggregateOperand();
      else if (insert->getNumIndices() == 1)
        return insert->getInsertedValueOperand();
      else
        break;
    }
    if (auto found = parts.find(whole); found != parts.end())
      return found->second[field];
    if (auto *constant = dyn_cast<Constant>(whole))
      if (Constant *part = constant->getAggregateElement(field))
        return part;
    Value *&part = taken[{whole, field}];
    if (!part) {
      auto *made = dyn_cast<Instruction>(whole);
      Function &function = made ? *made->getFunction() : *cast<Argument>(whole)->getParent();
      auto at = made ? *made->getInsertionPointAfterDef() : function.getEntryBlock().getFirstNonPHIOrDbgOrAlloca();
      IRBuilder<> builder(at->getParent(), at);
      part = builder.CreateExtractValue(whole, field);
    }
    return part;
  }

public:
  bool run(Function &function) {
    SmallVector<Instruction *> wholes;
    for (Instruction &instruction : instructions(function))
      if (isa<StructType>(instruction.getType()) && isa<PHINode, SelectInst>(instruction))
        wholes.push_back(&instruction);
    if (wholes.empty())
      return false;
    for (Instruction *whole : wholes) {
      IRBuilder<> builder(whole);
      auto &fields = parts[whole];
      for (Type *type : cast<StructType>(whole->getType())->elements())
        if (auto *phi = dyn_cast<PHINode>(whole))
          fields.push_back(builder.CreatePHI(type, phi->getNumIncomingValues()));
        else
          fields.push_back(SelectInst::Create(cast<SelectInst>(whole)->getCondition(), PoisonValue::get(type),
                                              PoisonValue::get(type), "", whole->getIterator()));
    }
    for (Instruction *whole : wholes)
      for (auto [field, part] : enumerate(parts[whole]))
        if (auto *phi = dyn_cast<PHINode>(whole)) {
          for (auto [value, from] : zip(phi->incoming_values(), phi->blocks()))
            cast<PHINode>(part)->addIncoming(partOf(value, field), from);
        } else {
          auto *select = cast<SelectInst>(whole);
          cast<SelectInst>(part)->setTrueValue(partOf(select->getTrueValue(), field));
          cast<SelectInst>(part)->setFalseValue(partOf(select->getFalseValue(), field));
        }
    for (Instruction *whole : wholes)
      for (User *user : make_early_inc_range(whole->users()))
        if (auto *extract = dyn_cast<ExtractValueInst>(user)) {
          Value *part = parts[whole][extract->getIndices()[0]];
          if (extract->getNumIndices() > 1)
            part = ExtractValueInst::Create(part, extract->getIndices().drop_front(), "", extract->getIterator());
          extract->replaceAllUsesWith(part);
          extract->eraseFromParent();
        }
    for (Instruction *whole : wholes)
      whole->dropAllReferences();
    for (Instruction *whole : wholes) {
      if (!whole->use_empty()) {
        auto at = isa<PHINode>(whole) ? whole->getParent()->getFirstInsertionPt() : std::next(whole->getIterator());
        IRBuilder<> builder(whole->getParent(), at);
        Value *joined = PoisonValue::get(whole->getType());
        for (auto [field, part] : enumerate(parts[whole]))
          joined = builder.CreateInsertValue(joined, part, field);
        whole->replaceAllUsesWith(joined);
      }
      whole->eraseFromParent();
    }
    return true;
  }
};

} // namespace

PreservedAnalyses SplitValues::run(Function &function, FunctionAnalysisManager &) {
  bool changed = false;
  // A field that is such a value, too, is split in the next round.
  while (Splitter().run(function))
    changed = true;
  if (!changed)
    return PreservedAnalyses::all();
  PreservedAnalyses kept;
  kept.preserveSet<CFGAnalyses>();
  return kept;
}

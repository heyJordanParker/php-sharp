// Has a `bool` be read and written as the byte it is in memory, as clang writes one.
//
// LLVM takes a number of one bit for one that memory can't hold in a row, so it makes no vector code of a loop over a
// `List<bool>`, and no `memset` of one that fills it.

#include "loops.h"

#include "llvm/IR/IRBuilder.h"
#include "llvm/IR/MDBuilder.h"

using namespace llvm;

PreservedAnalyses WholeBools::run(Function &function, FunctionAnalysisManager &) {
  constexpr unsigned Kept[] = {LLVMContext::MD_tbaa, LLVMContext::MD_alias_scope, LLVMContext::MD_noalias};
  SmallVector<Instruction *> accesses;
  for (BasicBlock &block : function)
    for (Instruction &instruction : block) {
      auto *load = dyn_cast<LoadInst>(&instruction);
      auto *store = dyn_cast<StoreInst>(&instruction);
      if ((load && load->isSimple() && load->getType()->isIntegerTy(1)) ||
          (store && store->isSimple() && store->getValueOperand()->getType()->isIntegerTy(1)))
        accesses.push_back(&instruction);
    }
  IRBuilder<> builder(function.getContext());
  Type *byte = builder.getInt8Ty();
  for (Instruction *access : accesses) {
    builder.SetInsertPoint(access);
    if (auto *load = dyn_cast<LoadInst>(access)) {
      LoadInst *whole = builder.CreateAlignedLoad(byte, load->getPointerOperand(), load->getAlign());
      whole->copyMetadata(*load, Kept);
      whole->setMetadata(LLVMContext::MD_range, MDBuilder(function.getContext()).createRange(APInt(8, 0), APInt(8, 2)));
      load->replaceAllUsesWith(builder.CreateTrunc(whole, load->getType(), "", /*IsNUW=*/true));
    } else {
      auto *store = cast<StoreInst>(access);
      Value *whole = builder.CreateZExt(store->getValueOperand(), byte);
      builder.CreateAlignedStore(whole, store->getPointerOperand(), store->getAlign())->copyMetadata(*store, Kept);
    }
    access->eraseFromParent();
  }
  if (accesses.empty())
    return PreservedAnalyses::all();
  PreservedAnalyses preserved;
  preserved.preserveSet<CFGAnalyses>();
  return preserved;
}

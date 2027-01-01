#pragma once

#include "llvm/Analysis/CGSCCPassManager.h"
#include "llvm/IR/PassManager.h"

// The bytes of a list's object, which sharp/runtime lays out, and where in it the start of its elements and their count
// are.
constexpr uint64_t ListSize = 40, ListStart = 16, ListLength = 24;

// Gives each innermost loop a copy without the checks that code before the loop can tell will pass.
struct CheckedLoops : llvm::PassInfoMixin<CheckedLoops> {
  llvm::PreservedAnalyses run(llvm::Function &function, llvm::FunctionAnalysisManager &analyses);
};

// Whether each object of the access's kind has the place, so it is there to read wherever the object is.
bool isOfEach(const llvm::Instruction &access);

// Has a read of a field take the value that the code before it wrote or read there.
struct ForwardedReads : llvm::PassInfoMixin<ForwardedReads> {
  llvm::PreservedAnalyses run(llvm::Function &function, llvm::FunctionAnalysisManager &analyses);
};

// Merges the phis that always hold the same value.
struct MergedPhis : llvm::PassInfoMixin<MergedPhis> {
  llvm::PreservedAnalyses run(llvm::Function &function, llvm::FunctionAnalysisManager &analyses);
};

// Has the fields of a value that several ways lead to come from these ways one by one.
struct SplitValues : llvm::PassInfoMixin<SplitValues> {
  llvm::PreservedAnalyses run(llvm::Function &function, llvm::FunctionAnalysisManager &analyses);
};

// Keeps each field that a loop writes in a register while the loop runs.
struct KeptFields : llvm::PassInfoMixin<KeptFields> {
  llvm::PreservedAnalyses run(llvm::Function &function, llvm::FunctionAnalysisManager &analyses);
};

// Has a short function that calls itself do the work of several of its calls in one.
struct Recursions : llvm::PassInfoMixin<Recursions> {
  llvm::PreservedAnalyses run(llvm::Module &module, llvm::ModuleAnalysisManager &analyses);
};

// Gives each function with a loop that calculates with floats a copy for the processors that do more of them at once.
struct WideLoops : llvm::PassInfoMixin<WideLoops> {
  llvm::PreservedAnalyses run(llvm::Module &module, llvm::ModuleAnalysisManager &analyses);
};

// Has each division by a number that is written take as few instructions as the numbers it divides need.
struct Divisions : llvm::PassInfoMixin<Divisions> {
  llvm::PreservedAnalyses run(llvm::Function &function, llvm::FunctionAnalysisManager &analyses);
};

// Has a loop that goes on in one half of what is left take that half with no jump.
struct Halves : llvm::PassInfoMixin<Halves> {
  llvm::PreservedAnalyses run(llvm::Function &function, llvm::FunctionAnalysisManager &analyses);
};

// Has a product with a small factor checked by the number it multiplies.
struct ShortFactors : llvm::PassInfoMixin<ShortFactors> {
  llvm::PreservedAnalyses run(llvm::Function &function, llvm::FunctionAnalysisManager &analyses);
};

// Has a `match` over all cases of an enum end in its last case.
struct WholeCases : llvm::PassInfoMixin<WholeCases> {
  llvm::PreservedAnalyses run(llvm::Function &function, llvm::FunctionAnalysisManager &analyses);
};

// Has a `bool` be read and written as a whole byte.
struct WholeBools : llvm::PassInfoMixin<WholeBools> {
  llvm::PreservedAnalyses run(llvm::Function &function, llvm::FunctionAnalysisManager &analyses);
};

// Has a loop that ends for one of two reasons say which it was by where it ends.
struct SplitExits : llvm::PassInfoMixin<SplitExits> {
  llvm::PreservedAnalyses run(llvm::Function &function, llvm::FunctionAnalysisManager &analyses);
};

// Gives each innermost loop that writes lists a copy for when no other holder reads them.
struct OwnedLoops : llvm::PassInfoMixin<OwnedLoops> {
  llvm::PreservedAnalyses run(llvm::Function &function, llvm::FunctionAnalysisManager &analyses);
};

// Has a short choice whose one way fails where a number overflows work both ways out.
struct FlatArms : llvm::PassInfoMixin<FlatArms> {
  llvm::PreservedAnalyses run(llvm::Function &function, llvm::FunctionAnalysisManager &analyses);
};

// Has code that divides several times ask for a zero once, before all of it.
struct EarlyChecks : llvm::PassInfoMixin<EarlyChecks> {
  llvm::PreservedAnalyses run(llvm::Function &function, llvm::FunctionAnalysisManager &analyses);
};

// Takes out the check of a negation that can't fail, since the number is a difference.
struct SureSigns : llvm::PassInfoMixin<SureSigns> {
  llvm::PreservedAnalyses run(llvm::Function &function, llvm::FunctionAnalysisManager &analyses);
};

// Has LLVM inline each function that is short but for what its failed checks do.
struct ShortFunctions : llvm::PassInfoMixin<ShortFunctions> {
  llvm::PreservedAnalyses run(llvm::LazyCallGraph::SCC &component, llvm::CGSCCAnalysisManager &analyses,
                              llvm::LazyCallGraph &graph, llvm::CGSCCUpdateResult &result);
};

#pragma once

#include "llvm/Analysis/CGSCCPassManager.h"
#include "llvm/IR/PassManager.h"

// Gives each innermost loop a copy without the checks that code before the loop can tell will pass.
struct CheckedLoops : llvm::PassInfoMixin<CheckedLoops> {
  llvm::PreservedAnalyses run(llvm::Function &function, llvm::FunctionAnalysisManager &analyses);
};

// Has LLVM inline each function that is short but for what its failed checks do.
struct ShortFunctions : llvm::PassInfoMixin<ShortFunctions> {
  llvm::PreservedAnalyses run(llvm::LazyCallGraph::SCC &component, llvm::CGSCCAnalysisManager &analyses,
                              llvm::LazyCallGraph &graph, llvm::CGSCCUpdateResult &result);
};

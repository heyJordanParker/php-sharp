// Divides by a number the source writes with one multiplication and one shift.
//
// LLVM does so too, but for a number of all 64 bits, which takes the multiplier 65, so it corrects each result with a
// few more instructions. Most numbers of a program are far smaller, as what a remainder leaves over is, times a small
// one. This looks for how large the number can be, also around a loop, and picks a multiplier for that.
//
// Granlund and Montgomery 1994, Division by Invariant Integers using Multiplication, section 4.

#include "loops.h"

#include "llvm/Analysis/ConstantFolding.h"
#include "llvm/Analysis/ValueTracking.h"
#include "llvm/IR/IRBuilder.h"
#include "llvm/IR/Operator.h"
#include "llvm/IR/PatternMatch.h"

using namespace llvm;
using namespace llvm::PatternMatch;

namespace {

using Wide = unsigned __int128;

constexpr Wide Every = ~uint64_t(0);

// The largest number that `value` can be. Where it is a phi that `seen` holds, the phi's own value comes back to it.
Wide most(Value *value, SmallPtrSetImpl<Value *> &seen, bool unchanged, unsigned depth) {
  if (auto *number = dyn_cast<ConstantInt>(value))
    return number->getZExtValue();
  if (!value->getType()->isIntegerTy(64) || depth > 8)
    return Every;
  uint64_t by = 0;
  Value *of, *other;
  auto next = [&](Value *part, bool same) { return most(part, seen, unchanged && same, depth + 1); };
  if (match(value, m_URem(m_Value(of), m_ConstantInt(by))) && by)
    return std::min<Wide>(next(of, false), by - 1);
  if (match(value, m_UDiv(m_Value(of), m_ConstantInt(by))) && by)
    return next(of, false) / by;
  if (match(value, m_LShr(m_Value(of), m_ConstantInt(by))) && by < 64)
    return next(of, false) >> by;
  if (match(value, m_And(m_Value(of), m_ConstantInt(by))))
    return std::min<Wide>(next(of, false), by);
  if (match(value, m_Mul(m_Value(of), m_Value(other)))) {
    Wide product = next(of, false) * next(other, false);
    return std::min(product, Every);
  }
  if (match(value, m_Add(m_Value(of), m_Value(other))))
    return std::min(next(of, false) + next(other, false), Every);
  if (match(value, m_Select(m_Value(), m_Value(of), m_Value(other))))
    return std::max(next(of, true), next(other, true));
  if (auto *phi = dyn_cast<PHINode>(value)) {
    if (!seen.insert(phi).second)
      return unchanged ? 0 : Every;
    Wide largest = 0;
    for (Value *given : phi->incoming_values())
      largest = std::max(largest, most(given, seen, true, depth + 1));
    seen.erase(phi);
    return largest;
  }
  return Every;
}

} // namespace

PreservedAnalyses Divisions::run(Function &function, FunctionAnalysisManager &) {
  SmallVector<std::pair<BinaryOperator *, uint64_t>> found;
  const DataLayout &layout = function.getDataLayout();
  for (BasicBlock &block : function)
    for (Instruction &instruction : block) {
      uint64_t by = 0;
      // LLVM asks whether a division leaves nothing over with one multiplication.
      auto asks = [](User *user) { return isa<ICmpInst>(user) && match(user->getOperand(1), m_Zero()); };
      if (instruction.getType()->isIntegerTy(64) &&
          match(&instruction, m_CombineOr(m_UDiv(m_Value(), m_ConstantInt(by)), m_URem(m_Value(), m_ConstantInt(by)))) &&
          !isPowerOf2_64(by) && by && !all_of(instruction.users(), asks))
        found.push_back({cast<BinaryOperator>(&instruction), by});
    }
  bool changed = false;
  for (auto [division, by] : found) {
    Value *number = division->getOperand(0);
    SmallPtrSet<Value *, 8> seen;
    Wide largest = most(number, seen, true, 0);
    largest = std::min<Wide>(largest, computeKnownBits(number, SimplifyQuery(layout, division)).getMaxValue().getZExtValue());
    if (MDNode *said = division->getMetadata("sharp.most"))
      largest = std::min<Wide>(largest, mdconst::extract<ConstantInt>(said->getOperand(0))->getZExtValue());
    // The multiplier is the least number from 2^shift / by on, and is off by less than one part in the largest number.
    unsigned shift = 0;
    uint64_t multiplier = 0;
    bool narrow = false;
    for (unsigned bits = 1; bits < 127 && !shift; bits++) {
      Wide power = Wide(1) << bits, times = power / by + 1, over = times * by - power;
      if (times > Every)
        break;
      if (over * largest >= power || (bits < 64 && times * largest > Every))
        continue;
      shift = bits, multiplier = uint64_t(times), narrow = bits < 64;
    }
    // LLVM's own way is as short for a number that can be any.
    if (!shift || largest == Every)
      continue;
    IRBuilder<> builder(division);
    Value *result;
    if (narrow) {
      result = builder.CreateLShr(builder.CreateNUWMul(number, builder.getInt64(multiplier)), shift);
    } else {
      Type *wide = builder.getInt128Ty();
      Value *product = builder.CreateNUWMul(builder.CreateZExt(number, wide), ConstantInt::get(wide, multiplier));
      result = builder.CreateTrunc(builder.CreateLShr(product, shift), builder.getInt64Ty());
    }
    if (division->getOpcode() == Instruction::URem)
      result = builder.CreateNUWSub(number, builder.CreateNUWMul(result, builder.getInt64(by)));
    division->replaceAllUsesWith(result);
    division->eraseFromParent();
    changed = true;
  }
  if (!changed)
    return PreservedAnalyses::all();
  PreservedAnalyses kept;
  kept.preserveSet<CFGAnalyses>();
  return kept;
}

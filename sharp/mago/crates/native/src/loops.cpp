// Takes the checks out of a program's innermost loops.
//
// PHP# checks each index and each `+` of an `int`. LLVM drops a check it can prove, but most hold only because the
// numbers of a run are small, which nothing in the source says. So a loop becomes two. Code before it looks once at the
// numbers the loop starts from: how often it turns, how long its lists are, and what else its checks rest on. Where every
// check is sure to pass, the loop without them runs, which LLVM then turns into vector code. Else the loop runs as written.
//
// This is what HotSpot calls loop predication, with the original loop in the place of its deoptimization.

#include "loops.h"

#include "llvm/Analysis/AliasAnalysis.h"
#include "llvm/Analysis/MemoryLocation.h"
#include "llvm/Analysis/ValueTracking.h"
#include "llvm/Analysis/LoopInfo.h"
#include "llvm/Analysis/ScalarEvolution.h"
#include "llvm/Analysis/ScalarEvolutionExpressions.h"
#include "llvm/Analysis/TargetTransformInfo.h"
#include "llvm/IR/Dominators.h"
#include "llvm/IR/IRBuilder.h"
#include "llvm/IR/IntrinsicInst.h"
#include "llvm/IR/MDBuilder.h"
#include "llvm/IR/Module.h"
#include "llvm/IR/PatternMatch.h"
#include "llvm/Transforms/Utils/BasicBlockUtils.h"
#include "llvm/Transforms/Utils/Cloning.h"
#include "llvm/Transforms/Utils/LCSSA.h"
#include "llvm/Transforms/Utils/LoopSimplify.h"
#include "llvm/Transforms/Utils/LoopUtils.h"
#include "llvm/Transforms/Utils/ScalarEvolutionExpander.h"

using namespace llvm;
using namespace llvm::PatternMatch;

namespace {

using Wide = __int128;

// The least and the greatest value a number has in the loop, both signed.
struct Range {
  Wide least, most;

  bool fits(unsigned width) const {
    Wide end = Wide(1) << (width - 1);
    return least >= -end && most < end;
  }
  Range with(Range other) const { return {std::min(least, other.least), std::max(most, other.most)}; }
  Range operator+(Range other) const { return {least + other.least, most + other.most}; }
  Range operator-(Range other) const { return {least - other.most, most - other.least}; }
  Range operator*(Range other) const {
    Wide ends[] = {least * other.least, least * other.most, most * other.least, most * other.most};
    return {*std::min_element(ends, ends + 4), *std::max_element(ends, ends + 4)};
  }
};

using Found = std::optional<Range>;

// The most instructions of a loop that is worth a second copy.
constexpr unsigned Largest = 400;

// How many places a table has at most that a masked number picks from.
constexpr Wide Few = 1 << 16;

// What has to hold before the loop for its checks to pass, and which those are.
class Plan {
public:
  Plan(Loop &loop, ScalarEvolution &evolution, BasicBlock *counted, unsigned bits, bool negative)
      : loop(loop), evolution(evolution), counted(counted), bits(bits), negative(negative) {
    turns = evolution.getExitCount(&loop, counted);
  }

  // The conditions of branches out of the loop that never leave it, each with the value it then has.
  SmallVector<std::pair<CondBrInst *, bool>> passed;
  // What an unsigned comparison has to say before the loop: the first is below the second.
  SmallVector<std::pair<const SCEV *, const SCEV *>> below;
  // The numbers from outside the loop that have to be small.
  SmallSetVector<Value *, 8> small;
  bool countIsSmall = false;
  // Whether an index is held within a list.
  bool walksNear = false;

  unsigned limitBits() const { return bits; }
  bool isNegative() const { return negative; }

  void look() {
    for (BasicBlock *block : loop.blocks()) {
      auto *branch = dyn_cast<CondBrInst>(block->getTerminator());
      if (!branch || block == counted)
        continue;
      bool leaves[] = {!loop.contains(branch->getSuccessor(0)), !loop.contains(branch->getSuccessor(1))};
      if (leaves[0] == leaves[1])
        continue;
      // The loop goes on where the condition has this value.
      bool stays = leaves[1];
      if (auto said = decide(branch->getCondition(), stays); said && *said == stays)
        passed.push_back({branch, stays});
    }
  }

  Found of(Value *value) {
    auto known = ranges.find(value);
    if (known != ranges.end())
      return known->second;
    if (!value->getType()->isIntegerTy() || value->getType()->getIntegerBitWidth() > 64)
      return std::nullopt;
    // A number that rests on itself has no range but through its phi.
    ranges[value] = std::nullopt;
    Found found = work(value);
    if (found && !found->fits(value->getType()->getIntegerBitWidth()))
      found = std::nullopt;
    ranges[value] = found;
    return found;
  }

private:
  Loop &loop;
  ScalarEvolution &evolution;
  BasicBlock *counted;
  unsigned bits;
  bool negative;
  const SCEV *turns;
  DenseMap<Value *, Found> ranges;

  Range limit() const {
    Wide end = Wide(1) << bits;
    return {negative ? -end : 0, end - 1};
  }

  static Range signedOf(const ConstantRange &range) {
    return {range.getSignedMin().getSExtValue(), range.getSignedMax().getSExtValue()};
  }

  // How often the loop turns again, at most.
  Found count() {
    if (isa<SCEVCouldNotCompute>(turns))
      return std::nullopt;
    APInt most = evolution.getUnsignedRangeMax(turns);
    if (most.getActiveBits() <= bits)
      return Range{0, Wide(most.getZExtValue())};
    countIsSmall = true;
    return Range{0, (Wide(1) << bits) - 1};
  }

  Found work(Value *value) {
    if (auto *number = dyn_cast<ConstantInt>(value))
      return Range{number->getSExtValue(), number->getSExtValue()};
    if (loop.isLoopInvariant(value)) {
      Range known = signedOf(evolution.getSignedRange(evolution.getSCEV(value)));
      Range wanted = limit();
      if (known.least >= wanted.least && known.most <= wanted.most)
        return known;
      small.insert(value);
      return Range{std::max(known.least, wanted.least), std::min(known.most, wanted.most)};
    }
    auto *instruction = cast<Instruction>(value);
    if (auto *phi = dyn_cast<PHINode>(instruction))
      return phi->getParent() == loop.getHeader() ? turning(*phi) : merged(*phi);
    if (auto *part = dyn_cast<ExtractValueInst>(instruction)) {
      auto *checked = dyn_cast<WithOverflowInst>(part->getAggregateOperand());
      if (!checked || part->getIndices()[0] != 0)
        return std::nullopt;
      return binary(checked->getBinaryOp(), checked->getLHS(), checked->getRHS());
    }
    if (auto *operation = dyn_cast<BinaryOperator>(instruction))
      return binary(operation->getOpcode(), operation->getOperand(0), operation->getOperand(1));
    if (auto *select = dyn_cast<SelectInst>(instruction)) {
      Found yes = of(select->getTrueValue()), no = of(select->getFalseValue());
      return yes && no ? Found(yes->with(*no)) : std::nullopt;
    }
    if (auto *extremum = dyn_cast<MinMaxIntrinsic>(instruction)) {
      Found one = of(extremum->getLHS()), other = of(extremum->getRHS());
      if (!one || !other || (!extremum->isSigned() && (one->least < 0 || other->least < 0)))
        return std::nullopt;
      bool least = extremum->getPredicate() == CmpInst::ICMP_SLT || extremum->getPredicate() == CmpInst::ICMP_ULT;
      if (least)
        return Range{std::min(one->least, other->least), std::min(one->most, other->most)};
      return Range{std::max(one->least, other->least), std::max(one->most, other->most)};
    }
    if (isa<SExtInst>(instruction) || isa<FreezeInst>(instruction))
      return inner(instruction->getOperand(0));
    if (isa<ZExtInst>(instruction)) {
      unsigned width = instruction->getOperand(0)->getType()->getIntegerBitWidth();
      Found held = inner(instruction->getOperand(0));
      return held && held->least >= 0 ? held : Found(Range{0, (Wide(1) << width) - 1});
    }
    if (isa<TruncInst>(instruction))
      return of(instruction->getOperand(0));
    if (auto *load = dyn_cast<LoadInst>(instruction)) {
      if (MDNode *range = load->getMetadata(LLVMContext::MD_range))
        return signedOf(getConstantRangeFromMetadata(*range));
      return whole(load->getType()->getIntegerBitWidth());
    }
    return std::nullopt;
  }

  // The range of a narrow number, which is no more than its type.
  Found inner(Value *value) {
    Found found = of(value);
    return found ? found : whole(value->getType()->getIntegerBitWidth());
  }

  static Found whole(unsigned width) {
    if (width > 32)
      return std::nullopt;
    Wide end = Wide(1) << (width - 1);
    return Range{-end, end - 1};
  }

  Found binary(unsigned operation, Value *left, Value *right) {
    Found one = of(left), other = of(right);
    if (operation == Instruction::And) {
      for (Found side : {one, other})
        if (side && side->least >= 0)
          return Range{0, side->most};
      return std::nullopt;
    }
    if (operation == Instruction::URem || operation == Instruction::SRem) {
      if (!other || other->least <= 0)
        return std::nullopt;
      bool natural = one && one->least >= 0;
      if (operation == Instruction::URem && !natural)
        return std::nullopt;
      return Range{natural ? 0 : 1 - other->most, other->most - 1};
    }
    if (!one || !other)
      return std::nullopt;
    switch (operation) {
    case Instruction::Add:
      return *one + *other;
    case Instruction::Sub:
      return *one - *other;
    case Instruction::Mul:
      return *one * *other;
    case Instruction::UDiv:
    case Instruction::LShr:
      if (one->least < 0)
        return std::nullopt;
      [[fallthrough]];
    case Instruction::SDiv:
    case Instruction::AShr: {
      bool shifts = operation == Instruction::LShr || operation == Instruction::AShr;
      if (shifts ? other->least != other->most || other->least < 0 || other->least > 63 : other->least <= 0)
        return std::nullopt;
      auto by = [&](Wide number, Wide amount) { return shifts ? number >> int(amount) : number / amount; };
      return Range{std::min(by(one->least, other->least), by(one->least, other->most)),
                   std::max(by(one->most, other->least), by(one->most, other->most))};
    }
    case Instruction::Shl:
      if (other->least != other->most || other->least < 0 || other->least > 62)
        return std::nullopt;
      return *one * Range{Wide(1) << int(other->least), Wide(1) << int(other->least)};
    case Instruction::Or:
    case Instruction::Xor: {
      if (one->least < 0 || other->least < 0)
        return std::nullopt;
      Wide end = 1;
      while (end <= std::max(one->most, other->most))
        end <<= 1;
      return Range{0, end - 1};
    }
    default:
      return std::nullopt;
    }
  }

  Found merged(PHINode &phi) {
    Found all;
    for (Value *value : phi.incoming_values()) {
      Found found = of(value);
      if (!found)
        return std::nullopt;
      all = all ? all->with(*found) : *found;
    }
    return all;
  }

  // A number each turn adds to: what it starts from, and as many steps as the loop turns again.
  Found turning(PHINode &phi) {
    BasicBlock *before = loop.getLoopPreheader(), *latch = loop.getLoopLatch();
    Found start = of(phi.getIncomingValueForBlock(before));
    Value *next = phi.getIncomingValueForBlock(latch);
    if (!start)
      return std::nullopt;
    Found step = change(next, phi, 0);
    if (!step)
      return std::nullopt;
    if (step->least >= 0)
      if (Found bound = tested(next))
        return Range{start->least, std::max(start->most, bound->most)};
    Found times = count();
    if (!times)
      return std::nullopt;
    Range grown = *step * *times;
    return Range{start->least + std::min(grown.least, Wide(0)), start->most + std::max(grown.most, Wide(0))};
  }

  // What the end of a turn found `next` to be, where it goes on only below a number from outside the loop.
  Found tested(Value *next) {
    if (counted != loop.getLoopLatch())
      return std::nullopt;
    auto *branch = cast<CondBrInst>(counted->getTerminator());
    auto *compare = dyn_cast<ICmpInst>(branch->getCondition());
    if (!compare)
      return std::nullopt;
    CmpInst::Predicate goes = compare->getPredicate();
    if (!loop.contains(branch->getSuccessor(0)))
      goes = CmpInst::getInversePredicate(goes);
    Value *left = compare->getOperand(0), *right = compare->getOperand(1);
    if (right == next) {
      std::swap(left, right);
      goes = CmpInst::getSwappedPredicate(goes);
    }
    if (left != next || !loop.isLoopInvariant(right) || (goes != CmpInst::ICMP_SLT && goes != CmpInst::ICMP_SLE))
      return std::nullopt;
    return of(right);
  }

  // How much `value` differs from the phi of the same turn.
  Found change(Value *value, PHINode &phi, unsigned depth) {
    if (value == &phi)
      return Range{0, 0};
    auto *instruction = dyn_cast<Instruction>(value);
    if (!instruction || !loop.contains(instruction) || depth > 8)
      return std::nullopt;
    Value *left = nullptr, *right = nullptr;
    bool subtracts = false;
    if (auto *part = dyn_cast<ExtractValueInst>(instruction)) {
      auto *checked = dyn_cast<WithOverflowInst>(part->getAggregateOperand());
      if (!checked || part->getIndices()[0] != 0 || checked->getBinaryOp() == Instruction::Mul)
        return std::nullopt;
      left = checked->getLHS(), right = checked->getRHS();
      subtracts = checked->getBinaryOp() == Instruction::Sub;
    } else if (auto *operation = dyn_cast<BinaryOperator>(instruction)) {
      if (operation->getOpcode() != Instruction::Add && operation->getOpcode() != Instruction::Sub)
        return std::nullopt;
      left = operation->getOperand(0), right = operation->getOperand(1);
      subtracts = operation->getOpcode() == Instruction::Sub;
    } else if (auto *select = dyn_cast<SelectInst>(instruction)) {
      Found yes = change(select->getTrueValue(), phi, depth + 1);
      Found no = change(select->getFalseValue(), phi, depth + 1);
      return yes && no ? Found(yes->with(*no)) : std::nullopt;
    } else if (auto *join = dyn_cast<PHINode>(instruction)) {
      if (join->getParent() == loop.getHeader())
        return std::nullopt;
      Found all;
      for (Value *incoming : join->incoming_values()) {
        Found found = change(incoming, phi, depth + 1);
        if (!found)
          return std::nullopt;
        all = all ? all->with(*found) : *found;
      }
      return all;
    } else {
      return std::nullopt;
    }
    if (Found before = change(left, phi, depth + 1))
      if (Found by = of(right))
        return subtracts ? *before - *by : *before + *by;
    if (!subtracts)
      if (Found before = change(right, phi, depth + 1))
        if (Found by = of(left))
          return *before + *by;
    return std::nullopt;
  }

  // The value the condition has on every turn. `wanted` is the one that keeps the loop going, which a comparison made
  // before the loop can make sure of.
  std::optional<bool> decide(Value *condition, bool wanted) {
    if (auto *constant = dyn_cast<ConstantInt>(condition))
      return !constant->isZero();
    Value *left, *right;
    if (match(condition, m_Not(m_Value(left)))) {
      auto said = decide(left, !wanted);
      return said ? std::optional<bool>(!*said) : std::nullopt;
    }
    if (match(condition, m_LogicalOr(m_Value(left), m_Value(right))) ||
        match(condition, m_LogicalAnd(m_Value(left), m_Value(right)))) {
      bool both = match(condition, m_LogicalAnd(m_Value(), m_Value()));
      // An `or` is false, and an `and` true, where both sides are.
      auto one = decide(left, both), other = decide(right, both);
      if (one && other && *one == both && *other == both)
        return both;
      return std::nullopt;
    }
    if (auto *part = dyn_cast<ExtractValueInst>(condition)) {
      auto *checked = dyn_cast<WithOverflowInst>(part->getAggregateOperand());
      if (!checked || part->getIndices()[0] != 1 || !checked->isSigned())
        return std::nullopt;
      Found result = binary(checked->getBinaryOp(), checked->getLHS(), checked->getRHS());
      if (result && result->fits(checked->getLHS()->getType()->getIntegerBitWidth()))
        return false;
      return std::nullopt;
    }
    auto *compare = dyn_cast<ICmpInst>(condition);
    if (!compare || !compare->getOperand(0)->getType()->isIntegerTy())
      return std::nullopt;
    CmpInst::Predicate goes = wanted ? compare->getPredicate() : compare->getInversePredicate();
    left = compare->getOperand(0), right = compare->getOperand(1);
    if (goes == CmpInst::ICMP_UGT || goes == CmpInst::ICMP_UGE) {
      std::swap(left, right);
      goes = CmpInst::getSwappedPredicate(goes);
    }
    if (goes == CmpInst::ICMP_ULT && (stays(left, right) || staysWithin(left, right) || staysFew(left, right)))
      return wanted;
    if (holds(goes, left, right))
      return wanted;
    return std::nullopt;
  }

  bool holds(CmpInst::Predicate goes, Value *left, Value *right) {
    Found one = of(left), other = of(right);
    if (!one || !other)
      return false;
    bool natural = one->least >= 0 && other->least >= 0;
    switch (goes) {
    case CmpInst::ICMP_NE:
      return one->most < other->least || other->most < one->least;
    case CmpInst::ICMP_ULT:
      return natural && one->most < other->least;
    case CmpInst::ICMP_ULE:
      return natural && one->most <= other->least;
    case CmpInst::ICMP_SLT:
      return one->most < other->least;
    case CmpInst::ICMP_SLE:
      return one->most <= other->least;
    case CmpInst::ICMP_SGT:
      return one->least > other->most;
    case CmpInst::ICMP_SGE:
      return one->least >= other->most;
    default:
      return false;
    }
  }

  // Whether an index held between 0 and a number from outside the loop, as `Math.max(0, Math.min(last, at))`, can be said
  // before the loop to be one there is.
  bool staysWithin(Value *index, Value *length) {
    if (!evolution.isSCEVable(index->getType()) || !loop.isLoopInvariant(length))
      return false;
    Value *one, *other;
    const SCEV *zero = evolution.getZero(index->getType());
    bool isSigned = match(index, m_c_SMax(m_c_SMin(m_Value(one), m_Value(other)), m_Zero()));
    if (!isSigned && !match(index, m_UMin(m_Value(one), m_Value(other))) &&
        !match(index, m_c_SMin(m_Value(one), m_CombineAnd(m_Value(other), m_c_SMax(m_Value(), m_Zero())))))
      return false;
    for (Value *last : {one, other})
      if (loop.isLoopInvariant(last)) {
        const SCEV *most = evolution.getSCEV(last);
        walksNear = true;
        below.push_back({isSigned ? evolution.getSMaxExpr(most, zero) : most, evolution.getSCEV(length)});
        return true;
      }
    return false;
  }

  // Whether an index that is always one of the first few, as `hash & 255`, can be said before the loop to be one there is.
  bool staysFew(Value *index, Value *length) {
    if (!evolution.isSCEVable(index->getType()) || !loop.isLoopInvariant(length))
      return false;
    Found found = of(index);
    if (!found || found->least < 0 || found->most >= Few)
      return false;
    below.push_back({evolution.getConstant(index->getType(), uint64_t(found->most)), evolution.getSCEV(length)});
    return true;
  }

  // Whether an index that each turn moves on by the same step can be said before the loop to stay below the length.
  bool stays(Value *index, Value *length) {
    if (isa<SCEVCouldNotCompute>(turns) || !evolution.isSCEVable(index->getType()))
      return false;
    const SCEV *end = evolution.getSCEV(length);
    auto *moves = dyn_cast<SCEVAddRecExpr>(evolution.getSCEV(index));
    if (!evolution.isLoopInvariant(end, &loop) || !moves || moves->getLoop() != &loop || !moves->isAffine())
      return false;
    auto *step = dyn_cast<SCEVConstant>(moves->getStepRecurrence(evolution));
    if (!step || turns->getType() != end->getType())
      return false;
    const SCEV *start = moves->getStart();
    if (step->getAPInt().isOne()) {
      // The first index is below the length, and so is the one after every further turn.
      below.push_back({start, end});
      below.push_back({turns, evolution.getMinusSCEV(end, start)});
      return true;
    }
    if (step->getAPInt().isAllOnes()) {
      below.push_back({start, end});
      below.push_back({turns, evolution.getAddExpr(start, evolution.getOne(start->getType()))});
      return true;
    }
    if (step->getAPInt().isStrictlyPositive() && step->getAPInt().getActiveBits() < 16) {
      // The count is small, so the way the index goes fits a word.
      Found times = count();
      if (!times)
        return false;
      below.push_back({start, end});
      below.push_back({evolution.getMulExpr(turns, step), evolution.getMinusSCEV(end, start)});
      return true;
    }
    return false;
  }
};

// Writes plain operations in the loop for those whose checks went, in the form vector code is short for.
void simplify(Loop &loop, Plan &plan, function_ref<Value *(Value *)> in) {
  // The original's instruction with the one to change, read before any changes.
  SmallVector<std::pair<Instruction *, Instruction *>> operations;
  for (BasicBlock *block : loop.blocks())
    for (Instruction &instruction : *block)
      operations.push_back({&instruction, cast<Instruction>(in(&instruction))});
  for (auto [original, instruction] : operations) {
    IRBuilder<> builder(instruction);
    if (auto *checked = dyn_cast<WithOverflowInst>(original)) {
      auto *mine = cast<WithOverflowInst>(instruction);
      ExtractValueInst *value = nullptr;
      for (User *user : original->users())
        if (auto *part = dyn_cast<ExtractValueInst>(user); part && part->getIndices()[0] == 0)
          value = part;
      if (!value || !plan.of(value) || !checked->isSigned())
        continue;
      Value *plain = builder.CreateBinOp(checked->getBinaryOp(), mine->getLHS(), mine->getRHS());
      if (auto *operation = dyn_cast<BinaryOperator>(plain))
        operation->setHasNoSignedWrap();
      SmallVector<User *> users(mine->users());
      for (User *user : users) {
        auto *part = dyn_cast<ExtractValueInst>(user);
        if (!part)
          continue;
        part->replaceAllUsesWith(part->getIndices()[0] == 0 ? plain : builder.getFalse());
      }
      continue;
    }
    if (original->getOpcode() == Instruction::SDiv) {
      Found left = plan.of(original->getOperand(0)), right = plan.of(original->getOperand(1));
      if (left && right && left->least >= 0 && right->least > 0)
        instruction->replaceAllUsesWith(
            builder.CreateUDiv(instruction->getOperand(0), instruction->getOperand(1)));
      continue;
    }
    if (original->getOpcode() == Instruction::SIToFP && original->getOperand(0)->getType()->isIntegerTy(64)) {
      Found held = plan.of(original->getOperand(0));
      if (!held)
        continue;
      if (!held->fits(32)) {
        // x86 has no instruction for a vector of longer ones, but the bits of one below 2^52 are those of 2^52 plus it.
        if (held->least >= 0 && held->most < Wide(1) << 52 && instruction->getType()->isDoubleTy()) {
          Value *bits = builder.CreateOr(instruction->getOperand(0), builder.getInt64(0x4330000000000000));
          Value *base = ConstantFP::get(builder.getDoubleTy(), 4503599627370496.0);
          instruction->replaceAllUsesWith(builder.CreateFSub(builder.CreateBitCast(bits, builder.getDoubleTy()), base));
        }
        continue;
      }
      instruction->replaceAllUsesWith(builder.CreateSIToFP(
          builder.CreateTrunc(instruction->getOperand(0), builder.getInt32Ty()), instruction->getType()));
    }
  }
}

// Reads where a list starts and how long it is once, before a loop that writes neither. LLVM leaves such a read in the loop
// where a turn may end before it, as it can't tell that the list is there. A local's list always is, or it is null.
void readBefore(Loop &loop, AAResults &aliases) {
  SmallVector<Instruction *> writes;
  SmallVector<LoadInst *> loads;
  for (BasicBlock *block : loop.blocks())
    for (Instruction &instruction : *block) {
      if (instruction.mayWriteToMemory())
        writes.push_back(&instruction);
      if (auto *load = dyn_cast<LoadInst>(&instruction); load && load->isSimple())
        loads.push_back(load);
    }
  Instruction *before = loop.getLoopPreheader()->getTerminator();
  const DataLayout &layout = before->getDataLayout();
  for (LoadInst *load : loads) {
    MDNode *tag = load->getMetadata(LLVMContext::MD_tbaa);
    auto *type = tag ? dyn_cast<MDNode>(tag->getOperand(0)) : nullptr;
    auto *name = type ? dyn_cast<MDString>(type->getOperand(0)) : nullptr;
    if (!name || (name->getString() != "start" && name->getString() != "length"))
      continue;
    APInt offset(64, 0);
    Value *list = load->getPointerOperand()->stripAndAccumulateConstantOffsets(layout, offset, true);
    if (!loop.isLoopInvariant(list) || offset.isNegative() || offset.uge(ListSize))
      continue;
    MemoryLocation place = MemoryLocation::get(load);
    if (any_of(writes, [&](Instruction *write) { return isModSet(aliases.getModRefInfo(write, place)); }))
      continue;
    IRBuilder<> builder(before);
    if (!isKnownNonZero(list, SimplifyQuery(layout, before))) {
      Module &module = *before->getModule();
      auto *bytes = ArrayType::get(builder.getInt8Ty(), ListSize);
      auto *none = cast<GlobalVariable>(module.getOrInsertGlobal("sharp.no.list", bytes, [&] {
        auto *made = new GlobalVariable(module, bytes, /*isConstant=*/true, GlobalValue::PrivateLinkage,
                                        ConstantAggregateZero::get(bytes), "sharp.no.list");
        made->setAlignment(Align(8));
        return made;
      }));
      list = builder.CreateSelect(builder.CreateIsNull(list), none, list);
    }
    Value *slot = builder.CreateConstInBoundsGEP1_64(builder.getInt8Ty(), list, offset.getZExtValue());
    auto *read = builder.CreateAlignedLoad(load->getType(), slot, load->getAlign());
    read->copyMetadata(*load, {LLVMContext::MD_tbaa, LLVMContext::MD_range});
    load->replaceAllUsesWith(read);
    load->eraseFromParent();
  }
}

bool isCold(BasicBlock *block) {
  for (unsigned depth = 0; block && depth < 3; depth++) {
    if (isa<UnreachableInst>(block->getTerminator()))
      return true;
    for (Instruction &instruction : *block)
      if (auto *call = dyn_cast<CallBase>(&instruction); call && call->hasFnAttr(Attribute::Cold))
        return true;
    block = block->getSingleSuccessor();
  }
  return false;
}

// The block whose branch ends the loop once it turned as often as code before it can tell.
BasicBlock *countedExit(Loop &loop, ScalarEvolution &evolution) {
  SmallVector<BasicBlock *> exiting;
  loop.getExitingBlocks(exiting);
  BasicBlock *latch = loop.getLoopLatch(), *found = nullptr;
  for (BasicBlock *block : exiting) {
    auto *branch = dyn_cast<CondBrInst>(block->getTerminator());
    if (!branch)
      continue;
    BasicBlock *out = branch->getSuccessor(loop.contains(branch->getSuccessor(0)) ? 1 : 0);
    if (isCold(out) || isa<SCEVCouldNotCompute>(evolution.getExitCount(&loop, block)))
      continue;
    if (block == latch)
      return block;
    found = block;
  }
  if (found)
    return found;
  return latch && isa<CondBrInst>(latch->getTerminator()) ? latch : nullptr;
}

constexpr char Done[] = "sharp.loop.checked";

bool isDone(Loop &loop) { return findOptionMDForLoop(&loop, Done) != nullptr; }

// Gives the loop its copy, and says in `touched` whether it changed the function.
void split(Loop &loop, Function &function, bool &touched, DominatorTree &dominators, LoopInfo &loops, ScalarEvolution &evolution,
           AssumptionCache &assumptions, const TargetTransformInfo &costs, AAResults &aliases) {
  addStringMetadataToLoop(&loop, Done, 1);
  unsigned size = 0;
  bool checks = false;
  for (BasicBlock *block : loop.blocks()) {
    size += block->size();
    for (Instruction &instruction : *block) {
      if (auto *call = dyn_cast<CallBase>(&instruction); call && !isa<IntrinsicInst>(call))
        return;
      if (isa<IndirectBrInst, SwitchInst, CallBrInst>(&instruction))
        return;
      if (!instruction.isTerminator() && instruction.getType()->isTokenTy())
        return;
    }
    checks |= loop.isLoopExiting(block) && block != loop.getLoopLatch();
  }
  if (!checks || size > Largest)
    return;
  if (!countedExit(loop, evolution))
    return;
  touched = true;
  simplifyLoop(&loop, &dominators, &loops, &evolution, &assumptions, nullptr, /*PreserveLCSSA=*/false);
  formLCSSARecursively(loop, dominators, &loops, &evolution);
  if (!loop.isLoopSimplifyForm())
    return;
  readBefore(loop, aliases);
  evolution.forgetLoop(&loop);
  BasicBlock *counted = countedExit(loop, evolution);
  if (!counted)
    return;

  // The largest numbers that prove the most checks.
  std::unique_ptr<Plan> best;
  for (bool negative : {false, true})
    for (unsigned bits : {40u, 31u, 24u, 20u, 15u}) {
      auto plan = std::make_unique<Plan>(loop, evolution, counted, bits, negative);
      plan->look();
      if (!best || plan->passed.size() > best->passed.size())
        best = std::move(plan);
    }
  if (best->passed.empty())
    return;

  SCEVExpander expander(evolution, "checks");
  Instruction *before = loop.getLoopPreheader()->getTerminator();
  const SCEV *turns = evolution.getExitCount(&loop, counted);
  SmallVector<const SCEV *> written;
  for (auto [left, right] : best->below)
    written.append({left, right});
  if (best->countIsSmall)
    written.push_back(turns);
  for (const SCEV *each : written)
    if (!expander.isSafeToExpandAt(each, before) ||
        expander.isHighCostExpansion(each, &loop, 8, &costs, before))
      return;

  IRBuilder<> builder(before);
  Value *passes = nullptr;
  auto wants = [&](Value *condition) {
    if (auto *constant = dyn_cast<ConstantInt>(condition); constant && constant->isOne())
      return;
    passes = passes ? builder.CreateAnd(passes, condition) : condition;
  };
  for (auto [left, right] : best->below) {
    if (evolution.isKnownPredicate(CmpInst::ICMP_ULT, left, right))
      continue;
    Value *one = expander.expandCodeFor(left, left->getType(), before);
    Value *other = expander.expandCodeFor(right, right->getType(), before);
    wants(builder.CreateICmpULT(one, other));
  }
  auto isSmall = [&](Value *value, bool negative) {
    unsigned width = value->getType()->getIntegerBitWidth();
    if (width <= best->limitBits())
      return;
    APInt end = APInt::getOneBitSet(width, best->limitBits());
    if (negative)
      value = builder.CreateAdd(value, ConstantInt::get(value->getType(), end));
    wants(builder.CreateICmpULT(value, ConstantInt::get(value->getType(), negative ? end.shl(1) : end)));
  };
  for (Value *value : best->small)
    isSmall(builder.CreateFreeze(value), best->isNegative());
  if (best->countIsSmall)
    isSmall(expander.expandCodeFor(turns, turns->getType(), before), false);

  if (!passes) {
    // Every check is sure to pass.
    simplify(loop, *best, [](Value *value) { return value; });
    for (auto [branch, stays] : best->passed)
      branch->setCondition(ConstantInt::getBool(branch->getContext(), stays));
    evolution.forgetLoop(&loop);
    return;
  }

  // What the loop gives the code after it goes through a phi of each exit, which the copy joins.
  BasicBlock *check = loop.getLoopPreheader();
  BasicBlock *start = SplitBlock(check, check->getTerminator(), &dominators, &loops, nullptr, "sure");
  ValueToValueMapTy copies;
  SmallVector<BasicBlock *> blocks;
  Loop *copy = cloneLoopWithPreheader(start, check, &loop, copies, ".sure", &loops, &dominators, blocks);
  remapInstructionsInBlocks(blocks, copies);
  SmallVector<BasicBlock *> exits;
  loop.getUniqueExitBlocks(exits);
  for (BasicBlock *exit : exits)
    for (PHINode &phi : exit->phis())
      for (unsigned at = 0, end = phi.getNumIncomingValues(); at < end; at++)
        if (loop.contains(phi.getIncomingBlock(at))) {
          Value *given = phi.getIncomingValue(at);
          auto found = copies.find(given);
          phi.addIncoming(found == copies.end() ? given : cast<Value>(found->second),
                          cast<BasicBlock>(copies[phi.getIncomingBlock(at)]));
        }
  Instruction *end = check->getTerminator();
  builder.SetInsertPoint(end);
  builder.CreateCondBr(passes, copy->getLoopPreheader(), start,
                       MDBuilder(function.getContext()).createLikelyBranchWeights());
  end->eraseFromParent();
  auto in = [&](Value *value) -> Value * {
    auto found = copies.find(value);
    return found == copies.end() ? value : cast<Value>(found->second);
  };
  for (auto [branch, stays] : best->passed)
    cast<CondBrInst>(in(branch))->setCondition(ConstantInt::getBool(branch->getContext(), stays));
  simplify(loop, *best, in);
  // One that holds its index within a list walks the few places around another, so it turns too few times to be unrolled.
  if (best->walksNear)
    addStringMetadataToLoop(copy, "llvm.loop.unroll.runtime.disable");
  // The loop as written runs seldom, so it stays short.
  addStringMetadataToLoop(&loop, "llvm.loop.vectorize.enable", 0);
  addStringMetadataToLoop(&loop, "llvm.loop.unroll.disable");
  return;
}

} // namespace

PreservedAnalyses CheckedLoops::run(Function &function, FunctionAnalysisManager &analyses) {
  bool changed = false;
  for (;;) {
    auto &loops = analyses.getResult<LoopAnalysis>(function);
    auto &dominators = analyses.getResult<DominatorTreeAnalysis>(function);
    auto &evolution = analyses.getResult<ScalarEvolutionAnalysis>(function);
    auto &assumptions = analyses.getResult<AssumptionAnalysis>(function);
    Loop *next = nullptr;
    for (Loop *loop : loops.getLoopsInPreorder())
      if (loop->isInnermost() && loop->getLoopPreheader() && loop->getLoopLatch() && !isDone(*loop)) {
        next = loop;
        break;
      }
    if (!next)
      break;
    auto &aliases = analyses.getResult<AAManager>(function);
    auto &costs = analyses.getResult<TargetIRAnalysis>(function);
    bool touched = false;
    split(*next, function, touched, dominators, loops, evolution, assumptions, costs, aliases);
    changed |= touched;
    if (touched)
      analyses.invalidate(function, PreservedAnalyses::none());
  }
  return changed ? PreservedAnalyses::none() : PreservedAnalyses::all();
}

// A check that fails leaves by a call that costs LLVM's inliner as much as one that runs, so a short function with a few
// checks looks long to it. This counts what runs.
PreservedAnalyses ShortFunctions::run(LazyCallGraph::SCC &component, CGSCCAnalysisManager &, LazyCallGraph &,
                                      CGSCCUpdateResult &) {
  constexpr unsigned Short = 40;
  if (component.size() != 1)
    return PreservedAnalyses::all();
  Function &function = component.begin()->getFunction();
  if (function.isDeclaration() || function.hasFnAttribute(Attribute::NoInline) || !function.hasLocalLinkage())
    return PreservedAnalyses::all();
  unsigned size = 0;
  for (BasicBlock &block : function) {
    if (isCold(&block))
      continue;
    for (Instruction &instruction : block) {
      if (auto *call = dyn_cast<CallBase>(&instruction); call && !isa<IntrinsicInst>(call)) {
        if (call->getCalledFunction() == &function)
          return PreservedAnalyses::all();
        size += 5;
      }
      size++;
    }
    if (size > Short)
      return PreservedAnalyses::all();
  }
  function.addFnAttr(Attribute::AlwaysInline);
  return PreservedAnalyses::all();
}

// The instructions of the function that run where no check fails, with a call as five, and its calls of itself there.
static unsigned measure(Function &function, SmallVectorImpl<CallBase *> &own) {
  unsigned size = 0;
  for (BasicBlock &block : function) {
    if (isCold(&block))
      continue;
    for (Instruction &instruction : block) {
      size++;
      auto *call = dyn_cast<CallBase>(&instruction);
      if (!call || isa<IntrinsicInst>(call))
        continue;
      size += 4;
      if (call->getCalledFunction() == &function)
        own.push_back(call);
    }
  }
  return size;
}

PreservedAnalyses Recursions::run(Module &module, ModuleAnalysisManager &) {
  constexpr unsigned Short = 60, Most = 400;
  bool changed = false;
  SmallVector<Function *> functions;
  for (Function &function : module)
    if (!function.isDeclaration() && !function.hasAvailableExternallyLinkage() &&
        !function.hasFnAttribute(Attribute::NoInline) && !function.isPresplitCoroutine())
      functions.push_back(&function);
  for (Function *function : functions) {
    SmallVector<CallBase *> own;
    unsigned size = measure(*function, own);
    if (own.empty() || size > Short)
      continue;
    ValueToValueMapTy values;
    Function *once = CloneFunction(function, values);
    once->setLinkage(GlobalValue::InternalLinkage);
    // Each round has the function do one more level of its calls, whose own calls are of the whole function again.
    for (bool grew = true; grew;) {
      own.clear();
      unsigned now = measure(*function, own);
      grew = false;
      if (now + own.size() * size > Most)
        break;
      for (CallBase *call : own) {
        call->setCalledFunction(once);
        InlineFunctionInfo info;
        if (InlineFunction(*call, info).isSuccess())
          grew = true;
        else
          call->setCalledFunction(function);
      }
      changed |= grew;
    }
    once->eraseFromParent();
  }
  return changed ? PreservedAnalyses::none() : PreservedAnalyses::all();
}

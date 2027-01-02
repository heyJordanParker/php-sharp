//! The loop over the instructions that read and write words, and those that answer two `int`s held by values of any
//! type. It calls nothing of the runtime, and so holds the next instruction and the register window in registers. What
//! each of those instructions does is written here once, and inlined into this loop and into the loop over every
//! instruction.

use super::Binary;
use super::Fault;
use super::Instruction;
use super::Register;
use super::Unary;
use super::bits;
use super::float;
use super::floats;
use super::integers;
use super::of_ints;
use super::unary;
use sharp_runtime::ending;
use sharp_runtime::mixed::Mixed;

/// Runs from `next` to the first instruction this loop doesn't run, and gives where that one is. A fault gives where
/// the run goes on after the instruction that made it.
#[inline(never)]
pub(super) fn run<const WINDOW: usize>(
    instructions: &[Instruction],
    mut next: *const Instruction,
    w: &mut [i64; WINDOW],
    v: &mut [Mixed],
) -> (*const Instruction, Result<(), Fault>) {
    loop {
        // SAFETY: `check_targets` proved that no jump leaves the function and that its last instruction returns, and no
        // return is run here.
        let instruction = unsafe { &*next };
        next = next.wrapping_add(1);
        macro_rules! here {
            () => {
                // SAFETY: `next` points into these instructions, or one past them.
                unsafe { next.offset_from_unsigned(instructions.as_ptr()) }
            };
        }
        macro_rules! go {
            ($to:expr) => {
                next = instructions.as_ptr().wrapping_add($to)
            };
        }
        // What an operation gives, where it gives no fault.
        macro_rules! divided {
            ($result:expr) => {
                match $result {
                    Ok(value) => value,
                    Err(fault) => return (next, Err(fault)),
                }
            };
        }
        macro_rules! jump_unless {
            ($holds:expr, $to:expr) => {{
                // A branch the processor predicts, so the next instruction waits for no comparison.
                let holds: bool = $holds;
                if !holds {
                    std::hint::cold_path();
                    go!($to as usize);
                }
            }};
        }
        macro_rules! loop_if {
            ($holds:expr, $to:expr) => {{
                let holds: bool = $holds;
                if holds {
                    if ending::asked() {
                        return (next, Err(Fault::Ended));
                    }
                    go!($to as usize);
                }
            }};
        }
        // An answer skips the instructions that answer any value. A branch on how many the processor predicts, so the
        // next instruction waits for no read of where it is.
        macro_rules! skip_to {
            ($done:expr) => {{
                let done = instructions.as_ptr().wrapping_add($done as usize);
                if done == next.wrapping_add(1) {
                    next = next.wrapping_add(1);
                } else if done == next.wrapping_add(2) {
                    std::hint::cold_path();
                    next = next.wrapping_add(2);
                } else if done == next.wrapping_add(3) {
                    std::hint::cold_path();
                    next = next.wrapping_add(3);
                } else {
                    std::hint::cold_path();
                    next = done;
                }
            }};
        }
        // Each goes on at the instructions after it, which do the same for any value, where this one has no answer.
        macro_rules! arithmetic {
            ($checked:ident, $to:expr, $one:expr, $two:expr, $done:expr) => {{
                if plain(v, $to)
                    && let (Some(one), Some(two)) = ($one, $two)
                    && let Some(result) = one.$checked(two)
                {
                    v[usize::from($to)] = Mixed::Int(result);
                    skip_to!($done);
                }
            }};
        }
        macro_rules! answered {
            ($operator:expr, $to:expr, $one:expr, $two:expr, $done:expr) => {{
                if plain(v, $to)
                    && let (Some(one), Some(two)) = ($one, $two)
                    && let Some(result) = of_ints($operator, one, two)
                {
                    v[usize::from($to)] = result;
                    skip_to!($done);
                }
            }};
        }
        macro_rules! jump_ints {
            ($holds:tt, $one:expr, $two:expr, $yes:expr, $no:expr) => {{
                if let (Some(one), Some(two)) = ($one, $two) {
                    macro_rules! taken {
                        ($target:expr) => {{
                            let target = $target as usize;
                            // Only a loop jumps back.
                            if instructions.as_ptr().wrapping_add(target) < next && ending::asked() {
                                return (next, Err(Fault::Ended));
                            }
                            go!(target);
                        }};
                    }
                    // A branch for each way, which the processor predicts, as `jump_unless` has.
                    if one $holds two {
                        taken!($yes);
                    } else {
                        std::hint::cold_path();
                        taken!($no);
                    }
                }
            }};
        }
        match *instruction {
            Instruction::Box { to, from } if plain(v, to) => v[usize::from(to)] = Mixed::Int(*at(w, from)),
            Instruction::AddInts { to, left, right, done } => {
                arithmetic!(checked_add, to, int_in(v, left), int_in(v, right), done);
            }
            Instruction::AddIntsImmediate { to, left, right, done } => {
                arithmetic!(checked_add, to, int_in(v, left), Some(i64::from(right)), done);
            }
            Instruction::AddIntsWord { to, left, right, done } => {
                arithmetic!(checked_add, to, int_in(v, left), Some(*at(w, right)), done);
            }
            Instruction::AddWordInts { to, left, right, done } => {
                arithmetic!(checked_add, to, Some(*at(w, left)), int_in(v, right), done);
            }
            Instruction::AddIntsFrom { to, left, right, done } => {
                arithmetic!(checked_add, to, Some(i64::from(left)), int_in(v, right), done);
            }
            Instruction::SubtractInts { to, left, right, done } => {
                arithmetic!(checked_sub, to, int_in(v, left), int_in(v, right), done);
            }
            Instruction::SubtractIntsImmediate { to, left, right, done } => {
                arithmetic!(checked_sub, to, int_in(v, left), Some(i64::from(right)), done);
            }
            Instruction::SubtractIntsWord { to, left, right, done } => {
                arithmetic!(checked_sub, to, int_in(v, left), Some(*at(w, right)), done);
            }
            Instruction::SubtractWordInts { to, left, right, done } => {
                arithmetic!(checked_sub, to, Some(*at(w, left)), int_in(v, right), done);
            }
            Instruction::SubtractIntsFrom { to, left, right, done } => {
                arithmetic!(checked_sub, to, Some(i64::from(left)), int_in(v, right), done);
            }
            Instruction::MultiplyInts { to, left, right, done } => {
                arithmetic!(checked_mul, to, int_in(v, left), int_in(v, right), done);
            }
            Instruction::MultiplyIntsImmediate { to, left, right, done } => {
                arithmetic!(checked_mul, to, int_in(v, left), Some(i64::from(right)), done);
            }
            Instruction::MultiplyIntsWord { to, left, right, done } => {
                arithmetic!(checked_mul, to, int_in(v, left), Some(*at(w, right)), done);
            }
            Instruction::MultiplyWordInts { to, left, right, done } => {
                arithmetic!(checked_mul, to, Some(*at(w, left)), int_in(v, right), done);
            }
            Instruction::MultiplyIntsFrom { to, left, right, done } => {
                arithmetic!(checked_mul, to, Some(i64::from(left)), int_in(v, right), done);
            }
            Instruction::RemainderInts { to, left, right, done } => {
                arithmetic!(checked_rem, to, int_in(v, left), int_in(v, right), done);
            }
            Instruction::RemainderIntsImmediate { to, left, right, done } => {
                arithmetic!(checked_rem, to, int_in(v, left), Some(i64::from(right)), done);
            }
            Instruction::RemainderIntsWord { to, left, right, done } => {
                arithmetic!(checked_rem, to, int_in(v, left), Some(*at(w, right)), done);
            }
            Instruction::RemainderWordInts { to, left, right, done } => {
                arithmetic!(checked_rem, to, Some(*at(w, left)), int_in(v, right), done);
            }
            Instruction::RemainderIntsFrom { to, left, right, done } => {
                arithmetic!(checked_rem, to, Some(i64::from(left)), int_in(v, right), done);
            }
            Instruction::Ints { operator, to, left, right, done } => {
                answered!(operator, to, int_in(v, left), int_in(v, right), done);
            }
            Instruction::IntsImmediate { operator, to, left, right, done } => {
                answered!(operator, to, int_in(v, left), Some(i64::from(right)), done);
            }
            Instruction::IntsWord { operator, to, left, right, done } => {
                answered!(operator, to, int_in(v, left), Some(*at(w, right)), done);
            }
            Instruction::WordInts { operator, to, left, right, done } => {
                answered!(operator, to, Some(*at(w, left)), int_in(v, right), done);
            }
            Instruction::IntsFrom { operator, to, left, right, done } => {
                answered!(operator, to, Some(i64::from(left)), int_in(v, right), done);
            }
            Instruction::JumpEqual { left, right, yes, to } => {
                jump_ints!(==, int_in(v, left), int_in(v, right), yes, to);
            }
            Instruction::JumpEqualImmediate { left, right, yes, to } => {
                jump_ints!(==, int_in(v, left), Some(i64::from(right)), yes, to);
            }
            Instruction::JumpEqualWord { left, right, yes, to } => {
                jump_ints!(==, int_in(v, left), Some(*at(w, right)), yes, to);
            }
            Instruction::JumpNotEqual { left, right, yes, to } => {
                jump_ints!(!=, int_in(v, left), int_in(v, right), yes, to);
            }
            Instruction::JumpNotEqualImmediate { left, right, yes, to } => {
                jump_ints!(!=, int_in(v, left), Some(i64::from(right)), yes, to);
            }
            Instruction::JumpNotEqualWord { left, right, yes, to } => {
                jump_ints!(!=, int_in(v, left), Some(*at(w, right)), yes, to);
            }
            Instruction::JumpLess { left, right, yes, to } => {
                jump_ints!(<, int_in(v, left), int_in(v, right), yes, to);
            }
            Instruction::JumpLessImmediate { left, right, yes, to } => {
                jump_ints!(<, int_in(v, left), Some(i64::from(right)), yes, to);
            }
            Instruction::JumpLessWord { left, right, yes, to } => {
                jump_ints!(<, int_in(v, left), Some(*at(w, right)), yes, to);
            }
            Instruction::JumpLessOrEqual { left, right, yes, to } => {
                jump_ints!(<=, int_in(v, left), int_in(v, right), yes, to);
            }
            Instruction::JumpLessOrEqualImmediate { left, right, yes, to } => {
                jump_ints!(<=, int_in(v, left), Some(i64::from(right)), yes, to);
            }
            Instruction::JumpLessOrEqualWord { left, right, yes, to } => {
                jump_ints!(<=, int_in(v, left), Some(*at(w, right)), yes, to);
            }
            Instruction::JumpGreater { left, right, yes, to } => {
                jump_ints!(>, int_in(v, left), int_in(v, right), yes, to);
            }
            Instruction::JumpGreaterImmediate { left, right, yes, to } => {
                jump_ints!(>, int_in(v, left), Some(i64::from(right)), yes, to);
            }
            Instruction::JumpGreaterWord { left, right, yes, to } => {
                jump_ints!(>, int_in(v, left), Some(*at(w, right)), yes, to);
            }
            Instruction::JumpGreaterOrEqual { left, right, yes, to } => {
                jump_ints!(>=, int_in(v, left), int_in(v, right), yes, to);
            }
            Instruction::JumpGreaterOrEqualImmediate { left, right, yes, to } => {
                jump_ints!(>=, int_in(v, left), Some(i64::from(right)), yes, to);
            }
            Instruction::JumpGreaterOrEqualWord { left, right, yes, to } => {
                jump_ints!(>=, int_in(v, left), Some(*at(w, right)), yes, to);
            }
            Instruction::Constant { to, word } => constant(w, to, word),
            Instruction::Copy { to, from } => copy(w, to, from),
            Instruction::Add { to, left, right } => divided!(add(w, to, left, right)),
            Instruction::Subtract { to, left, right } => divided!(subtract(w, to, left, right)),
            Instruction::Multiply { to, left, right } => divided!(multiply(w, to, left, right)),
            Instruction::Remainder { to, left, right } => divided!(remainder(w, to, left, right)),
            Instruction::AddImmediate { to, left, right } => divided!(add_immediate(w, to, left, right)),
            Instruction::SubtractImmediate { to, left, right } => divided!(subtract_immediate(w, to, left, right)),
            Instruction::SubtractFromImmediate { to, left, right } => {
                divided!(subtract_from_immediate(w, to, left, right))
            }
            Instruction::LoopIfLess { left, right, to } => loop_if!(less(w, left, right), to),
            Instruction::LoopIfLessOrEqual { left, right, to } => loop_if!(less_or_equal(w, left, right), to),
            Instruction::LoopIfLessImmediate { left, right, to } => loop_if!(less_immediate(w, left, right), to),
            Instruction::LoopIfLessOrEqualImmediate { left, right, to } => {
                loop_if!(less_or_equal_immediate(w, left, right), to)
            }
            Instruction::MultiplyImmediate { to, left, right } => divided!(multiply_immediate(w, to, left, right)),
            Instruction::RemainderImmediate { to, left, right } => remainder_immediate(w, to, left, right),
            Instruction::Int { operator, to, left, right } => divided!(of_two_ints(w, operator, to, left, right)),
            Instruction::Float { operator, to, left, right } => divided!(float_of_two(w, operator, to, left, right)),
            Instruction::Unary { operator, to, from } => divided!(of_one(w, operator, to, from)),
            Instruction::ToFloat { to, from } => to_float(w, to, from),
            Instruction::ToInt { to, from } => to_int(w, to, from),
            Instruction::Jump { to } => {
                divided!(back(to, here!()));
                go!(to as usize);
            }
            Instruction::JumpIfZero { value, to } => jump_unless!(!zero(w, value), to),
            Instruction::JumpIfNotZero { value, to } => jump_unless!(zero(w, value), to),
            Instruction::JumpUnlessEqual { left, right, to } => jump_unless!(equal(w, left, right), to),
            Instruction::JumpUnlessNotEqual { left, right, to } => jump_unless!(not_equal(w, left, right), to),
            Instruction::JumpUnlessLess { left, right, to } => jump_unless!(less(w, left, right), to),
            Instruction::JumpUnlessLessOrEqual { left, right, to } => jump_unless!(less_or_equal(w, left, right), to),
            Instruction::JumpUnlessEqualImmediate { left, right, to } => {
                jump_unless!(equal_immediate(w, left, right), to)
            }
            Instruction::JumpUnlessNotEqualImmediate { left, right, to } => {
                jump_unless!(not_equal_immediate(w, left, right), to)
            }
            Instruction::JumpUnlessLessImmediate { left, right, to } => {
                jump_unless!(less_immediate(w, left, right), to)
            }
            Instruction::JumpUnlessLessOrEqualImmediate { left, right, to } => {
                jump_unless!(less_or_equal_immediate(w, left, right), to)
            }
            Instruction::JumpUnlessGreaterImmediate { left, right, to } => {
                jump_unless!(greater_immediate(w, left, right), to)
            }
            Instruction::JumpUnlessGreaterOrEqualImmediate { left, right, to } => {
                jump_unless!(greater_or_equal_immediate(w, left, right), to)
            }
            Instruction::JumpUnlessFloatLess { left, right, to } => jump_unless!(float_less(w, left, right), to),
            Instruction::JumpUnlessFloatLessOrEqual { left, right, to } => {
                jump_unless!(float_less_or_equal(w, left, right), to)
            }
            _ => return (next.wrapping_sub(1), Ok(())),
        }
    }
}

/// The `int` a value of any type holds.
#[inline(always)]
pub(super) fn int_in(v: &[Mixed], register: Register) -> Option<i64> {
    match v[usize::from(register)] {
        Mixed::Int(held) => Some(held),
        _ => None,
    }
}

/// Whether writing over the value runs nothing of the program, as dropping an object may.
#[inline(always)]
fn plain(v: &[Mixed], register: Register) -> bool {
    matches!(v[usize::from(register)], Mixed::Null | Mixed::Bool(_) | Mixed::Int(_) | Mixed::Float(_))
}

/// The word of a register, which the window holds.
#[inline(always)]
fn at<const WINDOW: usize>(w: &mut [i64; WINDOW], register: Register) -> &mut i64 {
    &mut w[usize::from(register) & (WINDOW - 1)]
}

/// What the register holds.
#[inline(always)]
fn word<const WINDOW: usize>(w: &[i64; WINDOW], register: Register) -> i64 {
    w[usize::from(register) & (WINDOW - 1)]
}

#[inline(always)]
pub(super) fn constant<const WINDOW: usize>(w: &mut [i64; WINDOW], to: Register, word: i64) {
    *at(w, to) = word;
}

#[inline(always)]
pub(super) fn copy<const WINDOW: usize>(w: &mut [i64; WINDOW], to: Register, from: Register) {
    *at(w, to) = *at(w, from);
}

#[inline(always)]
pub(super) fn add<const WINDOW: usize>(
    w: &mut [i64; WINDOW],
    to: Register,
    left: Register,
    right: Register,
) -> Result<(), Fault> {
    *at(w, to) = at(w, left).checked_add(*at(w, right)).ok_or(Fault::Overflow)?;

    Ok(())
}

#[inline(always)]
pub(super) fn subtract<const WINDOW: usize>(
    w: &mut [i64; WINDOW],
    to: Register,
    left: Register,
    right: Register,
) -> Result<(), Fault> {
    *at(w, to) = at(w, left).checked_sub(*at(w, right)).ok_or(Fault::Overflow)?;

    Ok(())
}

#[inline(always)]
pub(super) fn multiply<const WINDOW: usize>(
    w: &mut [i64; WINDOW],
    to: Register,
    left: Register,
    right: Register,
) -> Result<(), Fault> {
    *at(w, to) = at(w, left).checked_mul(*at(w, right)).ok_or(Fault::Overflow)?;

    Ok(())
}

#[inline(always)]
pub(super) fn remainder<const WINDOW: usize>(
    w: &mut [i64; WINDOW],
    to: Register,
    left: Register,
    right: Register,
) -> Result<(), Fault> {
    let right = *at(w, right);
    if right == 0 {
        return Err(Fault::ModuloByZero);
    }
    *at(w, to) = at(w, left).wrapping_rem(right);

    Ok(())
}

#[inline(always)]
pub(super) fn add_immediate<const WINDOW: usize>(
    w: &mut [i64; WINDOW],
    to: Register,
    left: Register,
    right: i32,
) -> Result<(), Fault> {
    *at(w, to) = at(w, left).checked_add(i64::from(right)).ok_or(Fault::Overflow)?;

    Ok(())
}

#[inline(always)]
pub(super) fn subtract_immediate<const WINDOW: usize>(
    w: &mut [i64; WINDOW],
    to: Register,
    left: Register,
    right: i32,
) -> Result<(), Fault> {
    *at(w, to) = at(w, left).checked_sub(i64::from(right)).ok_or(Fault::Overflow)?;

    Ok(())
}

#[inline(always)]
pub(super) fn subtract_from_immediate<const WINDOW: usize>(
    w: &mut [i64; WINDOW],
    to: Register,
    left: i32,
    right: Register,
) -> Result<(), Fault> {
    *at(w, to) = i64::from(left).checked_sub(*at(w, right)).ok_or(Fault::Overflow)?;

    Ok(())
}

#[inline(always)]
pub(super) fn multiply_immediate<const WINDOW: usize>(
    w: &mut [i64; WINDOW],
    to: Register,
    left: Register,
    right: i32,
) -> Result<(), Fault> {
    *at(w, to) = at(w, left).checked_mul(i64::from(right)).ok_or(Fault::Overflow)?;

    Ok(())
}

#[inline(always)]
pub(super) fn remainder_immediate<const WINDOW: usize>(
    w: &mut [i64; WINDOW],
    to: Register,
    left: Register,
    right: i32,
) {
    *at(w, to) = at(w, left).wrapping_rem(i64::from(right));
}

#[inline(always)]
pub(super) fn of_two_ints<const WINDOW: usize>(
    w: &mut [i64; WINDOW],
    operator: Binary,
    to: Register,
    left: Register,
    right: Register,
) -> Result<(), Fault> {
    *at(w, to) = integers(operator, *at(w, left), *at(w, right))?;

    Ok(())
}

#[inline(always)]
pub(super) fn float_of_two<const WINDOW: usize>(
    w: &mut [i64; WINDOW],
    operator: Binary,
    to: Register,
    left: Register,
    right: Register,
) -> Result<(), Fault> {
    *at(w, to) = floats(operator, float(*at(w, left)), float(*at(w, right)))?;

    Ok(())
}

#[inline(always)]
pub(super) fn of_one<const WINDOW: usize>(
    w: &mut [i64; WINDOW],
    operator: Unary,
    to: Register,
    from: Register,
) -> Result<(), Fault> {
    *at(w, to) = unary(operator, *at(w, from))?;

    Ok(())
}

#[inline(always)]
pub(super) fn to_float<const WINDOW: usize>(w: &mut [i64; WINDOW], to: Register, from: Register) {
    *at(w, to) = bits(*at(w, from) as f64);
}

#[inline(always)]
pub(super) fn to_int<const WINDOW: usize>(w: &mut [i64; WINDOW], to: Register, from: Register) {
    *at(w, to) = float(*at(w, from)) as i64;
}

#[inline(always)]
pub(super) fn zero<const WINDOW: usize>(w: &[i64; WINDOW], value: Register) -> bool {
    word(w, value) == 0
}

#[inline(always)]
pub(super) fn equal<const WINDOW: usize>(w: &[i64; WINDOW], left: Register, right: Register) -> bool {
    word(w, left) == word(w, right)
}

#[inline(always)]
pub(super) fn not_equal<const WINDOW: usize>(w: &[i64; WINDOW], left: Register, right: Register) -> bool {
    word(w, left) != word(w, right)
}

#[inline(always)]
pub(super) fn less<const WINDOW: usize>(w: &[i64; WINDOW], left: Register, right: Register) -> bool {
    word(w, left) < word(w, right)
}

#[inline(always)]
pub(super) fn less_or_equal<const WINDOW: usize>(w: &[i64; WINDOW], left: Register, right: Register) -> bool {
    word(w, left) <= word(w, right)
}

#[inline(always)]
pub(super) fn equal_immediate<const WINDOW: usize>(w: &[i64; WINDOW], left: Register, right: i32) -> bool {
    word(w, left) == i64::from(right)
}

#[inline(always)]
pub(super) fn not_equal_immediate<const WINDOW: usize>(w: &[i64; WINDOW], left: Register, right: i32) -> bool {
    word(w, left) != i64::from(right)
}

#[inline(always)]
pub(super) fn less_immediate<const WINDOW: usize>(w: &[i64; WINDOW], left: Register, right: i32) -> bool {
    word(w, left) < i64::from(right)
}

#[inline(always)]
pub(super) fn less_or_equal_immediate<const WINDOW: usize>(w: &[i64; WINDOW], left: Register, right: i32) -> bool {
    word(w, left) <= i64::from(right)
}

#[inline(always)]
pub(super) fn greater_immediate<const WINDOW: usize>(w: &[i64; WINDOW], left: Register, right: i32) -> bool {
    word(w, left) > i64::from(right)
}

#[inline(always)]
pub(super) fn greater_or_equal_immediate<const WINDOW: usize>(w: &[i64; WINDOW], left: Register, right: i32) -> bool {
    word(w, left) >= i64::from(right)
}

#[inline(always)]
pub(super) fn float_less<const WINDOW: usize>(w: &[i64; WINDOW], left: Register, right: Register) -> bool {
    float(word(w, left)) < float(word(w, right))
}

#[inline(always)]
pub(super) fn float_less_or_equal<const WINDOW: usize>(w: &[i64; WINDOW], left: Register, right: Register) -> bool {
    float(word(w, left)) <= float(word(w, right))
}

/// Whether a jump back ends the run, since only a loop jumps back.
#[inline(always)]
pub(super) fn back(to: u32, after: usize) -> Result<(), Fault> {
    if (to as usize) < after && ending::asked() {
        return Err(Fault::Ended);
    }

    Ok(())
}

//! The loop over the instructions that read and write words alone. It calls nothing of the runtime, and so holds the
//! next instruction and the register window in registers.

use super::Fault;
use super::Instruction;
use super::bits;
use super::float;
use super::floats;
use super::integers;
use super::unary;
use sharp_runtime::ending;

/// Runs from `next` to the first instruction that is not on words alone, and gives where that one is. A fault gives
/// where the run goes on after the instruction that made it.
#[inline(never)]
pub(super) fn run<const WINDOW: usize>(
    instructions: &[Instruction],
    mut next: *const Instruction,
    w: &mut [i64; WINDOW],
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
        macro_rules! word {
            ($register:expr) => {
                w[$register as usize & (WINDOW - 1)]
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
        match *instruction {
            Instruction::Constant { to, word } => word!(to) = word,
            Instruction::Copy { to, from } => word!(to) = word!(from),
            Instruction::Add { to, left, right } => {
                word!(to) = divided!(word!(left).checked_add(word!(right)).ok_or(Fault::Overflow));
            }
            Instruction::Subtract { to, left, right } => {
                word!(to) = divided!(word!(left).checked_sub(word!(right)).ok_or(Fault::Overflow));
            }
            Instruction::Multiply { to, left, right } => {
                word!(to) = divided!(word!(left).checked_mul(word!(right)).ok_or(Fault::Overflow));
            }
            Instruction::Remainder { to, left, right } => {
                let right = word!(right);
                if right == 0 {
                    divided!(Err::<(), Fault>(Fault::ModuloByZero));
                }
                word!(to) = word!(left).wrapping_rem(right);
            }
            Instruction::AddImmediate { to, left, right } => {
                word!(to) = divided!(word!(left).checked_add(i64::from(right)).ok_or(Fault::Overflow));
            }
            Instruction::SubtractImmediate { to, left, right } => {
                word!(to) = divided!(word!(left).checked_sub(i64::from(right)).ok_or(Fault::Overflow));
            }
            Instruction::SubtractFromImmediate { to, left, right } => {
                word!(to) = divided!(i64::from(left).checked_sub(word!(right)).ok_or(Fault::Overflow));
            }
            Instruction::LoopIfLess { left, right, to } => loop_if!(word!(left) < word!(right), to),
            Instruction::LoopIfLessOrEqual { left, right, to } => loop_if!(word!(left) <= word!(right), to),
            Instruction::LoopIfLessImmediate { left, right, to } => {
                loop_if!(word!(left) < i64::from(right), to);
            }
            Instruction::LoopIfLessOrEqualImmediate { left, right, to } => {
                loop_if!(word!(left) <= i64::from(right), to);
            }
            Instruction::MultiplyImmediate { to, left, right } => {
                word!(to) = divided!(word!(left).checked_mul(i64::from(right)).ok_or(Fault::Overflow));
            }
            Instruction::RemainderImmediate { to, left, right } => {
                word!(to) = word!(left).wrapping_rem(i64::from(right));
            }
            Instruction::Int { operator, to, left, right } => {
                word!(to) = divided!(integers(operator, word!(left), word!(right)));
            }
            Instruction::Float { operator, to, left, right } => {
                word!(to) = divided!(floats(operator, float(word!(left)), float(word!(right))));
            }
            Instruction::Unary { operator, to, from } => word!(to) = divided!(unary(operator, word!(from))),
            Instruction::ToFloat { to, from } => word!(to) = bits(word!(from) as f64),
            Instruction::ToInt { to, from } => word!(to) = float(word!(from)) as i64,
            Instruction::Jump { to } => {
                // Only a loop jumps back.
                if (to as usize) < here!() && ending::asked() {
                    return (next, Err(Fault::Ended));
                }
                go!(to as usize);
            }
            Instruction::JumpIfZero { value, to } => jump_unless!(word!(value) != 0, to),
            Instruction::JumpIfNotZero { value, to } => jump_unless!(word!(value) == 0, to),
            Instruction::JumpUnlessEqual { left, right, to } => jump_unless!(word!(left) == word!(right), to),
            Instruction::JumpUnlessNotEqual { left, right, to } => jump_unless!(word!(left) != word!(right), to),
            Instruction::JumpUnlessLess { left, right, to } => jump_unless!(word!(left) < word!(right), to),
            Instruction::JumpUnlessLessOrEqual { left, right, to } => {
                jump_unless!(word!(left) <= word!(right), to);
            }
            Instruction::JumpUnlessEqualImmediate { left, right, to } => {
                jump_unless!(word!(left) == i64::from(right), to);
            }
            Instruction::JumpUnlessNotEqualImmediate { left, right, to } => {
                jump_unless!(word!(left) != i64::from(right), to);
            }
            Instruction::JumpUnlessLessImmediate { left, right, to } => {
                jump_unless!(word!(left) < i64::from(right), to);
            }
            Instruction::JumpUnlessLessOrEqualImmediate { left, right, to } => {
                jump_unless!(word!(left) <= i64::from(right), to);
            }
            Instruction::JumpUnlessGreaterImmediate { left, right, to } => {
                jump_unless!(word!(left) > i64::from(right), to);
            }
            Instruction::JumpUnlessGreaterOrEqualImmediate { left, right, to } => {
                jump_unless!(word!(left) >= i64::from(right), to);
            }
            Instruction::JumpUnlessFloatLess { left, right, to } => {
                jump_unless!(float(word!(left)) < float(word!(right)), to);
            }
            Instruction::JumpUnlessFloatLessOrEqual { left, right, to } => {
                jump_unless!(float(word!(left)) <= float(word!(right)), to);
            }
            _ => return (next.wrapping_sub(1), Ok(())),
        }
    }
}

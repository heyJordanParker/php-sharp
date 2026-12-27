//! A compiled function's `goto`: the block of each label, and how many of the loops and `try`s around each `goto` are
//! around its label too. A `goto` leaves the others, which runs their `finally`s.

<<<<<<< HEAD
use mago_hash::HashMap;
use mago_hash::HashSet;

=======
>>>>>>> origin/th_ika7yk3twbiz-native
use inkwell::basic_block::BasicBlock;
use mago_hash::HashMap;
use mago_hash::HashSet;

use crate::mir::Statement;

#[derive(Default)]
pub(super) struct Jumps<'context, 'body> {
    /// The block of each label a `goto` or the label itself has asked for.
    pub(super) blocks: HashMap<&'body [u8], BasicBlock<'context>>,
    /// The labels whose statements are written.
    pub(super) placed: HashSet<&'body [u8]>,
    /// By each `goto`, how many of the loops and `try`s around it are around its label too.
    pub(super) kept: HashMap<*const Statement, usize>,
}

/// A loop or a `try` around a statement, and whether it is a loop, which a `switch` is too.
type Around = (*const Statement, bool);

#[derive(Default)]
struct Found<'body> {
    around: Vec<Around>,
    labels: HashMap<&'body [u8], Vec<Around>>,
    gotos: Vec<(&'body Statement, &'body [u8], Vec<Around>)>,
    /// How many `finally`s are around, whose statements are written once for each way out.
    finally: usize,
}

impl<'body> Found<'body> {
    fn walk(&mut self, statements: &'body [Statement]) -> Result<(), String> {
        for statement in statements {
            match statement {
                Statement::Label(name) => {
                    if self.finally > 0 {
                        return Err("A label in a `finally`".to_owned());
                    }
                    if self.labels.insert(name, self.around.clone()).is_some() {
                        return Err(format!("Label '{}' already defined", String::from_utf8_lossy(name)));
                    }
                }
                Statement::Goto(name) => self.gotos.push((statement, name, self.around.clone())),
                Statement::If { then, otherwise, .. } => {
                    self.walk(then)?;
                    self.walk(otherwise)?;
                }
                Statement::Loop { body, step, .. } => {
                    self.around.push((statement, true));
                    self.walk(body)?;
                    self.walk(step)?;
                    self.around.pop();
                }
                Statement::ForEach { body, .. } => {
                    self.around.push((statement, true));
                    self.walk(body)?;
                    self.around.pop();
                }
                Statement::Try { body, catches, finally } => {
                    self.around.push((statement, false));
                    self.walk(body)?;
                    for catch in catches {
                        self.walk(&catch.body)?;
                    }
                    self.around.pop();
                    self.finally += 1;
                    self.walk(finally)?;
                    self.finally -= 1;
                }
                _ => {}
            }
        }

        Ok(())
    }
}

impl<'body> Jumps<'_, 'body> {
    /// The jumps of a function's body, refused as PHP refuses them.
    pub(super) fn of(body: &'body [Statement]) -> Result<Self, String> {
        let mut found = Found::default();
        found.walk(body)?;
        let mut jumps = Self::default();
        for (goto, name, around) in found.gotos {
            let Some(label) = found.labels.get(name) else {
                return Err(format!("'goto' to undefined label '{}'", String::from_utf8_lossy(name)));
            };
            let kept = around.iter().zip(label).take_while(|(here, there)| here.0 == there.0).count();
            if label[kept..].iter().any(|(_, is_loop)| *is_loop) {
                return Err("'goto' into loop or switch statement is disallowed".to_owned());
            }
            jumps.kept.insert(std::ptr::from_ref(goto), kept);
        }

        Ok(jumps)
    }
}

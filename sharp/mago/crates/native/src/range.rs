//! The numbers from one `int` to another, and what the operators make of them.

use crate::mir::Binary;

/// Each `int` from `least` to `most`, or none where that is below it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Range {
    pub(crate) least: i64,
    pub(crate) most: i64,
}

impl Range {
    pub(crate) const ALL: Self = Self { least: i64::MIN, most: i64::MAX };
    pub(crate) const NONE: Self = Self { least: i64::MAX, most: i64::MIN };

    pub(crate) const fn of(value: i64) -> Self {
        Self { least: value, most: value }
    }

    /// The number and each greater one.
    pub(crate) const fn from(least: i64) -> Self {
        Self { least, most: i64::MAX }
    }

    pub(crate) const fn is_none(self) -> bool {
        self.least > self.most
    }

    /// Whether some number is not in it, and some is.
    pub(crate) const fn is_known(self) -> bool {
        !self.is_none() && (self.least > i64::MIN || self.most < i64::MAX)
    }

    pub(crate) const fn has(self, value: i64) -> bool {
        self.least <= value && value <= self.most
    }

    /// The numbers of either, and those between them.
    pub(crate) fn or(self, other: Self) -> Self {
        Self { least: self.least.min(other.least), most: self.most.max(other.most) }
    }

    /// The numbers of both.
    pub(crate) fn and(self, other: Self) -> Self {
        let both = Self { least: self.least.max(other.least), most: self.most.min(other.most) };

        if both.is_none() { Self::NONE } else { both }
    }

    /// The numbers of this one, where each side that is past `before` goes to the next of the `steps`, which are in
    /// order, or to the last `int` there is.
    pub(crate) fn up_to(self, before: Self, steps: &[i64]) -> Self {
        let least = if self.least < before.least {
            let below = steps.partition_point(|step| *step <= self.least);
            below.checked_sub(1).map_or(i64::MIN, |at| steps[at])
        } else {
            self.least
        };
        let most = if self.most > before.most {
            let above = steps.partition_point(|step| *step < self.most);
            steps.get(above).copied().unwrap_or(i64::MAX)
        } else {
            self.most
        };

        Self { least, most }
    }

    /// The greater of a number of each.
    pub(crate) fn most(self, other: Self) -> Self {
        Self { least: self.least.max(other.least), most: self.most.max(other.most) }
    }

    /// The lesser of a number of each.
    pub(crate) fn least(self, other: Self) -> Self {
        Self { least: self.least.min(other.least), most: self.most.min(other.most) }
    }

    pub(crate) fn minus(self, other: Self) -> (Self, bool) {
        self.operate(Binary::Subtract, other)
    }

    /// What the operator gives of a number of each, and whether that is an `int` for each two of them. Where it is none,
    /// the operator throws.
    pub(crate) fn operate(self, operator: Binary, other: Self) -> (Self, bool) {
        if self.is_none() || other.is_none() {
            return (Self::NONE, false);
        }
        let [least, most, from, to] = [self.least, self.most, other.least, other.most].map(i128::from);
        match operator {
            Binary::Add => Self::within(&[least + from, most + to]),
            Binary::Subtract => Self::within(&[least - to, most - from]),
            Binary::Multiply => Self::within(&[least * from, least * to, most * from, most * to]),
            Binary::Divide => self.divided(other),
            Binary::Remainder => (self.left_over(other), true),
            Binary::Compare => (Self { least: -1, most: 1 }, true),
            Binary::BitwiseAnd => {
                let most = match (self.least >= 0, other.least >= 0) {
                    (true, true) => self.most.min(other.most),
                    (true, false) => self.most,
                    (false, true) => other.most,
                    (false, false) => return (Self::ALL, true),
                };

                (Self { least: 0, most }, true)
            }
            Binary::BitwiseOr | Binary::BitwiseXor if self.least >= 0 && other.least >= 0 => {
                let ones = |most: i64| i64::MAX.checked_shr(most.leading_zeros().saturating_sub(1)).unwrap_or(0);

                (Self { least: 0, most: ones(self.most.max(other.most)) }, true)
            }
            Binary::ShiftLeft if other.least >= 0 && other.most < 63 => {
                let by = [1i128 << from, 1i128 << to];
                let (range, fits) = Self::within(&[least * by[0], least * by[1], most * by[0], most * by[1]]);

                (if fits { range } else { Self::ALL }, true)
            }
            Binary::ShiftRight if other.least >= 0 => {
                let [few, many] = [other.least, other.most].map(|count| count.min(63));
                let least = (self.least >> few).min(self.least >> many);
                let most = (self.most >> few).max(self.most >> many);

                (Self { least, most }, true)
            }
            _ => (Self::ALL, false),
        }
    }

    /// The numbers from the least to the greatest of the results, without those that no `int` is.
    fn within(results: &[i128]) -> (Self, bool) {
        let least = results.iter().copied().min().unwrap_or(0);
        let most = results.iter().copied().max().unwrap_or(0);
        let [start, end] = [i64::MIN, i64::MAX].map(i128::from);
        if least > end || most < start {
            return (Self::NONE, false);
        }
        let clipped = |value: i128| value.clamp(start, end) as i64;

        (Self { least: clipped(least), most: clipped(most) }, least >= start && most <= end)
    }

    fn divided(self, other: Self) -> (Self, bool) {
        let fits = !(self.has(i64::MIN) && other.has(-1));
        if other.has(0) {
            // Each result is as far from 0 as what is divided, or nearer.
            let far = self.least.unsigned_abs().max(self.most.unsigned_abs());
            let far = i64::try_from(far).unwrap_or(i64::MAX);
            let least = if self.least >= 0 && other.least >= 0 { 0 } else { -far };
            let least = if far == i64::MAX && least < 0 { i64::MIN } else { least };

            return (Self { least, most: far }, fits);
        }
        let [least, most, from, to] = [self.least, self.most, other.least, other.most].map(i128::from);
        let (range, _) = Self::within(&[least / from, least / to, most / from, most / to]);

        (range, fits)
    }

    /// What a division leaves over, which has the sign of what is divided.
    fn left_over(self, other: Self) -> Self {
        let far = other.least.unsigned_abs().max(other.most.unsigned_abs()).saturating_sub(1);
        let far = i64::try_from(far).unwrap_or(i64::MAX);

        Self {
            least: if self.least >= 0 { 0 } else { self.least.max(-far) },
            most: if self.most <= 0 { 0 } else { self.most.min(far) },
        }
    }

    /// The numbers of this one that the comparison with some number of the other holds for.
    pub(crate) fn compared(self, operator: Binary, other: Self) -> Self {
        if self.is_none() || other.is_none() {
            return Self::NONE;
        }
        self.and(match operator {
            Binary::Less if other.most == i64::MIN => Self::NONE,
            Binary::Less => Self { least: i64::MIN, most: other.most - 1 },
            Binary::LessOrEqual => Self { least: i64::MIN, most: other.most },
            Binary::Greater if other.least == i64::MAX => Self::NONE,
            Binary::Greater => Self::from(other.least + 1),
            Binary::GreaterOrEqual => Self::from(other.least),
            Binary::Equal => other,
            Binary::NotEqual if other == Self::of(self.least) => {
                self.least.checked_add(1).map_or(Self::NONE, Self::from)
            }
            Binary::NotEqual if other == Self::of(self.most) => {
                self.most.checked_sub(1).map_or(Self::NONE, |most| Self { least: i64::MIN, most })
            }
            _ => Self::ALL,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each two numbers of two ranges give one of the result's, and an `int` where that is sure.
    #[test]
    fn a_result_is_in_the_range_of_the_results() {
        let ends = [i64::MIN, i64::MIN + 1, -300, -7, -1, 0, 1, 2, 5, 63, 64, 300, i64::MAX - 1, i64::MAX];
        let operators = [
            Binary::Add,
            Binary::Subtract,
            Binary::Multiply,
            Binary::Divide,
            Binary::Remainder,
            Binary::BitwiseAnd,
            Binary::BitwiseOr,
            Binary::BitwiseXor,
            Binary::ShiftLeft,
            Binary::ShiftRight,
        ];
        let ranges = ends.iter().flat_map(|least| {
            ends.iter().filter(move |most| least <= most).map(|most| Range { least: *least, most: *most })
        });
        let ranges: Vec<Range> = ranges.collect();
        let numbers = |range: Range| ends.into_iter().filter(move |value| range.has(*value));
        for operator in operators {
            for one in &ranges {
                for other in &ranges {
                    let (range, fits) = one.operate(operator, *other);
                    for left in numbers(*one) {
                        for right in numbers(*other) {
                            let result = match operator {
                                Binary::Add => left.checked_add(right),
                                Binary::Subtract => left.checked_sub(right),
                                Binary::Multiply => left.checked_mul(right),
                                Binary::Divide | Binary::Remainder if right == 0 => continue,
                                Binary::Divide => left.checked_div(right),
                                Binary::Remainder => Some(left.checked_rem(right).unwrap_or(0)),
                                Binary::BitwiseAnd => Some(left & right),
                                Binary::BitwiseOr => Some(left | right),
                                Binary::BitwiseXor => Some(left ^ right),
                                _ if right < 0 => continue,
                                Binary::ShiftLeft => Some(if right > 63 { 0 } else { left << right }),
                                _ => Some(left >> right.min(63)),
                            };
                            assert!(!fits || result.is_some(), "{operator:?} {left} {right}");
                            assert!(
                                result.is_none_or(|result| range.has(result)),
                                "{operator:?} {left} {right} gives {result:?}, and not one of {range:?}"
                            );
                        }
                    }
                }
            }
        }
    }
}

//! Whether whole numbers satisfy a set of inequalities, by the Omega test: Pugh, "The Omega Test", 1991.

use std::collections::BTreeMap;

/// `sum of coefficient × variable, plus constant, is at least 0`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Linear {
    pub terms: BTreeMap<usize, i128>,
    pub constant: i128,
}

/// The depth past which the test gives up, and answers that a solution may exist, so nothing is taken as shown.
const DEEPEST: usize = 24;
const LARGEST: usize = 256;

impl Linear {
    /// `self × factor + other × other_factor`, or None past what fits.
    pub(super) fn combined(&self, factor: i128, other: &Linear, other_factor: i128) -> Option<Linear> {
        let mut sum = Linear { terms: BTreeMap::new(), constant: self.constant.checked_mul(factor)? };
        sum.constant = sum.constant.checked_add(other.constant.checked_mul(other_factor)?)?;
        for (side, side_factor) in [(self, factor), (other, other_factor)] {
            for (variable, coefficient) in &side.terms {
                let entry = sum.terms.entry(*variable).or_insert(0);
                *entry = entry.checked_add(coefficient.checked_mul(side_factor)?)?;
            }
        }
        sum.terms.retain(|_, coefficient| *coefficient != 0);

        Some(sum)
    }

    /// The same inequality with its coefficients divided by what they share, which tightens the constant.
    fn reduced(mut self) -> Linear {
        let shared = self.terms.values().fold(0i128, |shared, coefficient| greatest(shared, *coefficient));
        if shared > 1 {
            self.terms.values_mut().for_each(|coefficient| *coefficient /= shared);
            self.constant = self.constant.div_euclid(shared);
        }

        self
    }
}

fn greatest(a: i128, b: i128) -> i128 {
    let (mut a, mut b) = (a.abs(), b.abs());
    while b != 0 {
        (a, b) = (b, a.rem_euclid(b));
    }

    a
}

/// Whether some whole numbers satisfy every inequality of `constraints`. True when the test gives up.
pub(super) fn satisfiable(constraints: Vec<Linear>) -> bool {
    solve(constraints, 0)
}

fn solve(constraints: Vec<Linear>, depth: usize) -> bool {
    if depth > DEEPEST || constraints.len() > LARGEST {
        return true;
    }

    let mut rows = Vec::with_capacity(constraints.len());
    for row in constraints {
        let row = row.reduced();
        if row.terms.is_empty() {
            if row.constant < 0 {
                return false;
            }
        } else if !rows.contains(&row) {
            rows.push(row);
        }
    }

    // Two inequalities that leave a sum no whole value have no solution, whatever the others say.
    for (place, row) in rows.iter().enumerate() {
        let opposite = |other: &Linear| {
            other.terms.len() == row.terms.len()
                && other.terms.iter().all(|(variable, coefficient)| row.terms.get(variable) == Some(&-coefficient))
        };
        if rows[place + 1..].iter().any(|other| opposite(other) && row.constant + other.constant < 0) {
            return false;
        }
    }

    // The variable whose elimination is exact and makes the fewest rows.
    let mut variables = BTreeMap::<usize, (usize, usize, bool, bool)>::new();
    for row in &rows {
        for (variable, coefficient) in &row.terms {
            let entry = variables.entry(*variable).or_insert((0, 0, true, true));
            if *coefficient > 0 {
                entry.0 += 1;
                entry.2 &= *coefficient == 1;
            } else {
                entry.1 += 1;
                entry.3 &= *coefficient == -1;
            }
        }
    }
    let Some((&variable, _)) =
        variables.iter().min_by_key(|(_, (lower, upper, below, above))| (!(*below || *above), lower * upper))
    else {
        return true;
    };

    let (mut lower, mut upper, mut others) = (Vec::new(), Vec::new(), Vec::new());
    for row in &rows {
        match row.terms.get(&variable) {
            Some(&coefficient) if coefficient > 0 => lower.push((coefficient, row)),
            Some(&coefficient) => upper.push((-coefficient, row)),
            None => others.push(row.clone()),
        }
    }

    let (mut real, mut dark) = (others.clone(), others);
    let mut exact = true;
    for (a, below) in &lower {
        for (b, above) in &upper {
            let Some(shadow) = above.combined(*a, below, *b) else {
                return true;
            };
            let mut shadow = shadow;
            shadow.terms.remove(&variable);
            exact &= *a == 1 || *b == 1;
            let mut darker = shadow.clone();
            darker.constant -= (a - 1) * (b - 1);
            real.push(shadow);
            dark.push(darker);
        }
    }

    if exact {
        return solve(real, depth + 1);
    }
    if solve(dark, depth + 1) {
        return true;
    }
    if !solve(real, depth + 1) {
        return false;
    }

    // Splinters: a solution outside the dark shadow sits near a lower bound.
    let largest = upper.iter().map(|(b, _)| *b).max().unwrap_or(1);
    for (a, below) in &lower {
        let last = (largest * a - a - largest).div_euclid(largest);
        for step in 0..=last.min(16) {
            let mut at_least = (*below).clone();
            at_least.constant -= step;
            let mut at_most = Linear { terms: BTreeMap::new(), constant: -at_least.constant };
            at_most.terms.extend(at_least.terms.iter().map(|(variable, coefficient)| (*variable, -coefficient)));
            let mut splinter = rows.clone();
            splinter.push(at_least);
            splinter.push(at_most);
            if solve(splinter, depth + 1) {
                return true;
            }
        }
        if last > 16 {
            return true;
        }
    }

    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(terms: &[(usize, i128)], constant: i128) -> Linear {
        Linear { terms: terms.iter().copied().collect(), constant }
    }

    #[test]
    fn whole_numbers_are_told_from_fractions() {
        // 2x >= 1 and 2x <= 1 has x = 1/2 alone.
        assert!(!satisfiable(vec![row(&[(0, 2)], -1), row(&[(0, -2)], 1)]));
        // 27 <= 11x + 13y <= 45 and -10 <= 7x - 9y <= 4, Pugh's example, has no whole solution.
        assert!(!satisfiable(vec![
            row(&[(0, 11), (1, 13)], -27),
            row(&[(0, -11), (1, -13)], 45),
            row(&[(0, 7), (1, -9)], 10),
            row(&[(0, -7), (1, 9)], 4),
        ]));
        // x >= 0, y > x, y - x <= 30 has one.
        assert!(satisfiable(vec![row(&[(0, 1)], 0), row(&[(1, 1), (0, -1)], -1), row(&[(1, -1), (0, 1)], 30)]));
    }
}

#[derive(Clone, Copy)]
struct Complex {
    real: f64,
    other: f64,
}

impl Complex {
    fn plus(self, by: Self) -> Self {
        Self { real: self.real + by.real, other: self.other + by.other }
    }

    fn minus(self, by: Self) -> Self {
        Self { real: self.real - by.real, other: self.other - by.other }
    }

    fn times(self, by: Self) -> Self {
        Self {
            real: self.real * by.real - self.other * by.other,
            other: self.real * by.other + self.other * by.real,
        }
    }

    fn over(self, by: Self) -> Self {
        let size = by.size();
        Self {
            real: (self.real * by.real + self.other * by.other) / size,
            other: (self.other * by.real - self.real * by.other) / size,
        }
    }

    fn size(self) -> f64 {
        self.real * self.real + self.other * self.other
    }
}

fn main() {
    let one = Complex { real: 1.0, other: 0.0 };
    let mut sum = 0i64;
    let mut last = one;
    for row in 0..200i64 {
        for column in 0..200i64 {
            let mut at = Complex {
                real: (column - 100) as f64 / 50.0 + 0.001,
                other: (row - 100) as f64 / 50.0 + 0.001,
            };
            let mut turns = 0;
            while turns < 40 {
                let square = at.times(at);
                let off = square.times(at).minus(one);
                if off.size() < 0.000001 {
                    break;
                }
                at = at.minus(off.over(square.plus(square).plus(square)));
                turns += 1;
            }
            sum += turns * if at.other > 0.5 { 2 } else if at.other < -0.5 { 3 } else { 1 };
            last = at;
        }
    }
    let round = |value: f64| (value * 1e3).round() / 1e3;
    println!("{sum} {} {}", round(last.real), round(last.other));
}

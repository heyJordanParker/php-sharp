fn sort(values: &mut [i64], low: i64, high: i64) {
    if low >= high {
        return;
    }
    let pivot = values[((low + high) / 2) as usize];
    let (mut left, mut right) = (low, high);
    while left <= right {
        while values[left as usize] < pivot {
            left += 1;
        }
        while values[right as usize] > pivot {
            right -= 1;
        }
        if left <= right {
            values.swap(left as usize, right as usize);
            left += 1;
            right -= 1;
        }
    }
    sort(values, low, right);
    sort(values, left, high);
}

fn main() {
    let mut x = 59i64;
    let mut sum = 0;
    for _ in 0..20 {
        let mut values: Vec<i64> = (0..1500)
            .map(|_| {
                x = x * 48271 % 2147483647;
                x % 10000
            })
            .collect();
        sort(&mut values, 0, 1499);
        sum = (sum * 31 + values[10] + values[700] * 3 + values[1499]) % 1000003;
    }
    println!("{sum}");
}

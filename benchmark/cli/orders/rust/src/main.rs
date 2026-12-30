fn orders(values: &[i64]) -> Vec<Vec<i64>> {
    if values.len() <= 1 {
        return vec![values.to_vec()];
    }
    let mut found = Vec::new();
    for i in 0..values.len() {
        let rest = [&values[..i], &values[i + 1..]].concat();
        for order in orders(&rest) {
            let mut all = vec![values[i]];
            all.extend(order);
            found.push(all);
        }
    }
    found
}

fn main() {
    let (mut count, mut sum) = (0, 0i64);
    for order in orders(&[1, 2, 3, 4, 5, 6, 7, 8]) {
        count += 1;
        sum = (sum * 31 + order[0] * order[7] + order[3]) % 1000003;
    }
    println!("{count} {sum}");
}

fn main() {
    let size = 120;
    let mut x = 5i64;
    let mut left: Vec<Vec<f64>> = Vec::new();
    let mut right: Vec<Vec<f64>> = Vec::new();
    for _ in 0..size {
        let mut one = Vec::new();
        let mut two = Vec::new();
        for _ in 0..size {
            x = x * 48271 % 2147483647;
            one.push((x % 100) as f64 / 10.0);
            two.push((x % 77) as f64 / 7.0);
        }
        left.push(one);
        right.push(two);
    }
    let turned: Vec<Vec<f64>> = (0..size).map(|column| right.iter().map(|row| row[column]).collect()).collect();
    let product: Vec<Vec<f64>> = left
        .iter()
        .map(|row| turned.iter().map(|column| row.iter().zip(column).map(|(a, b)| a * b).sum()).collect())
        .collect();
    let trace: f64 = (0..size).map(|at| product[at][at]).sum();
    let largest = product.iter().flatten().copied().fold(f64::MIN, f64::max);
    println!("{} {}", (trace * 1000.0).round() / 1000.0, (largest * 1000.0).round() / 1000.0);
}

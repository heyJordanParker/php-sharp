fn blurred(image: &[Vec<f64>], weights: &[f64]) -> Vec<Vec<f64>> {
    let reach = (weights.len() / 2) as i64;
    image
        .iter()
        .map(|row| {
            (0..row.len() as i64)
                .map(|x| {
                    let mut sum = 0.0;
                    for k in -reach..=reach {
                        let at = x + k;
                        if at >= 0 && at < row.len() as i64 {
                            sum += row[at as usize] * weights[(k + reach) as usize];
                        }
                    }
                    sum
                })
                .collect()
        })
        .collect()
}

fn turned(image: &[Vec<f64>]) -> Vec<Vec<f64>> {
    (0..image[0].len()).map(|x| image.iter().map(|row| row[x]).collect()).collect()
}

fn main() {
    let mut x = 77i64;
    let mut image: Vec<Vec<f64>> = (0..200)
        .map(|_| {
            (0..300)
                .map(|_| {
                    x = x * 48271 % 2147483647;
                    (x % 256) as f64 / 255.0
                })
                .collect()
        })
        .collect();
    let weights = [0.05, 0.1, 0.2, 0.3, 0.2, 0.1, 0.05];
    for _ in 0..6 {
        image = turned(&blurred(&image, &weights));
    }
    let sum: f64 = image.iter().map(|row| row.iter().sum::<f64>()).sum();
    println!("{} {} {}", image.len(), image[0].len(), (sum * 1000.0) as i64);
}

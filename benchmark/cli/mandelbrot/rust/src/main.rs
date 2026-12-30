fn main() {
    let size = 1000;
    let mut inside = 0;
    for y in 0..size {
        let ci = 2.0 * y as f64 / size as f64 - 1.0;
        for x in 0..size {
            let cr = 2.0 * x as f64 / size as f64 - 1.5;
            let (mut zr, mut zi) = (0.0f64, 0.0f64);
            let mut turn = 0;
            while turn < 100 && zr * zr + zi * zi <= 4.0 {
                (zr, zi) = (zr * zr - zi * zi + cr, 2.0 * zr * zi + ci);
                turn += 1;
            }
            if turn == 100 {
                inside += 1;
            }
        }
    }
    println!("{inside}");
}

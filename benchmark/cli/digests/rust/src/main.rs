use sha2::Digest;
use sha2::Sha256;

fn main() {
    let mut text = "start".to_string();
    let mut sum = 0;
    for _ in 0..20000 {
        let digest = Sha256::digest(text.as_bytes());
        text = digest.iter().map(|byte| format!("{byte:02x}")).collect();
        sum += text.len();
    }
    println!("{text} {sum}");
}

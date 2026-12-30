const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn encode(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for part in bytes.chunks(3) {
        let held = u32::from(part[0]) << 16
            | u32::from(*part.get(1).unwrap_or(&0)) << 8
            | u32::from(*part.get(2).unwrap_or(&0));
        for at in 0..4 {
            if at <= part.len() {
                text.push(LETTERS[(held >> (18 - 6 * at) & 63) as usize] as char);
            } else {
                text.push('=');
            }
        }
    }
    text
}

fn decode(text: &str) -> Vec<u8> {
    let mut places = [0u32; 256];
    for (at, letter) in LETTERS.iter().enumerate() {
        places[*letter as usize] = at as u32;
    }
    let mut bytes = Vec::with_capacity(text.len() / 4 * 3);
    for part in text.trim_end_matches('=').as_bytes().chunks(4) {
        let held = part.iter().fold(0, |held, letter| held << 6 | places[*letter as usize]) << (6 * (4 - part.len()));
        bytes.extend_from_slice(&held.to_be_bytes()[1..part.len()]);
    }
    bytes
}

fn main() {
    let numbers: Vec<u8> = (0..3000).map(|i| (i * 31 % 256) as u8).collect();
    let mut text = encode(&numbers);
    let mut sum = 0i64;
    for _ in 0..300 {
        let bytes = decode(&text);
        for value in &bytes {
            sum = (sum * 31 + i64::from(*value)) % 1000003;
        }
        let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
        sum += hex.len() as i64;
        let back: Vec<u8> =
            (0..hex.len()).step_by(2).map(|at| u8::from_str_radix(&hex[at..at + 2], 16).expect("hex")).collect();
        text = encode(&back);
    }
    println!("{sum} {}", text.len());
}

fn turned(text: &str, rotors: &[&str]) -> String {
    let letters = "abcdefghijklmnopqrstuvwxyz";
    let mut made = String::new();
    let mut turn = 0;
    for letter in text.chars() {
        let Some(mut at) = letters.find(letter) else {
            made.push(letter);
            continue;
        };
        for rotor in rotors {
            let from = (at + turn) % 26;
            at = letters.find(&rotor[from..from + 1]).unwrap_or(0);
        }
        made.push_str(&letters[at..at + 1]);
        turn += 1;
    }
    made
}

fn main() {
    let rotors: Vec<&str> =
        "ekmflgdqvzntowyhxuspaibrcj,ajdksiruxblhwtmcqgznpyfvoe,bdfhjlcprtxvznyeiwgakmusqo".split(',').collect();
    let mut text = String::from("the quick brown fox jumps over the lazy dog");
    let mut sum = 0;
    for _ in 0..1500 {
        text = turned(&text, &rotors);
        sum += text.find('e').unwrap_or(0);
    }
    println!("{text} {sum}");
}

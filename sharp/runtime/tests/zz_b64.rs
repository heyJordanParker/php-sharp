use sharp_runtime::base64::base64_decode;
use sharp_runtime::base64::base64_encode;

fn bytes(hex: &str) -> Vec<u8> {
    (0..hex.len()).step_by(2).map(|at| u8::from_str_radix(&hex[at..at + 2], 16).unwrap()).collect()
}

#[test]
fn base64_answers_as_php_does() {
    let cases = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../build/b64.tsv")).unwrap();
    let mut differ = 0;
    for line in cases.lines() {
        let field: Vec<&str> = line.split('\t').collect();
        let same = match field[0] {
            "encode" => base64_encode(&bytes(field[1])) == bytes(field[2]),
            _ => base64_decode(&bytes(field[1])) == (field[2] != "-").then(|| bytes(field[2])),
        };
        if !same {
            differ += 1;
            if differ < 5 {
                println!("{line}");
            }
        }
    }
    let avx512 = is_x86_feature_detected!("avx512vbmi");
    println!("{} cases, {differ} differ, AVX-512 VBMI {avx512}", cases.lines().count());
    assert_eq!(differ, 0);
}

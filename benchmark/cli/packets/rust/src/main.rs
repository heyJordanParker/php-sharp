use base64::Engine;
use base64::prelude::BASE64_STANDARD;

struct Packet {
    kind: u8,
    number: u16,
    data: Vec<u8>,
}

fn sum(bytes: &[u8]) -> u16 {
    bytes.iter().fold(0u32, |sum, byte| (sum * 31 + u32::from(*byte)) % 65521) as u16
}

impl Packet {
    fn written(&self) -> Vec<u8> {
        let mut body = vec![self.kind];
        body.extend(self.number.to_be_bytes());
        body.extend((self.data.len() as u16).to_be_bytes());
        body.extend(&self.data);
        let sum = sum(&body);
        body.extend(sum.to_be_bytes());
        body
    }

    fn read(bytes: &[u8]) -> Result<Packet, String> {
        if bytes.len() < 7 {
            return Err("too short".to_string());
        }
        let end = bytes.len() - 2;
        if sum(&bytes[..end]) != u16::from_be_bytes([bytes[end], bytes[end + 1]]) {
            return Err("damaged".to_string());
        }
        let length = usize::from(u16::from_be_bytes([bytes[3], bytes[4]]));
        let number = u16::from_be_bytes([bytes[1], bytes[2]]);
        Ok(Packet { kind: bytes[0], number, data: bytes[5..5 + length].to_vec() })
    }

    fn shown(&self) -> String {
        format!("{} {} {}", self.kind, self.number, BASE64_STANDARD.encode(&self.data))
    }
}

fn main() {
    let mut lines = Vec::new();
    let mut seed = 6i64;
    for number in 0..20000 {
        seed = seed * 16807 % 2147483647;
        let text = format!("reading {} of sensor {} at {number}", seed % 1000, seed / 1024 % 50);
        let packet = Packet { kind: (seed % 5) as u8, number: number as u16, data: text.into_bytes() };
        lines.push(hex::encode(packet.written()));
    }
    let (mut damaged, mut bytes) = (0, 0);
    let mut packets = Vec::new();
    for (index, line) in lines.iter().enumerate() {
        let written = if index % 97 == 0 { line.replacen('7', "8", 1) } else { line.clone() };
        match Packet::read(&hex::decode(written).unwrap()) {
            Ok(packet) => {
                bytes += packet.data.len();
                packets.push(packet);
            }
            Err(_) => damaged += 1,
        }
    }
    println!("{} packets of {bytes} bytes, {damaged} damaged", packets.len());
    for packet in packets.iter().take(3) {
        println!("{}", packet.shown());
    }
}

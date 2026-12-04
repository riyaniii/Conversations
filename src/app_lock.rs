use std::num::NonZeroU32;

use ring::rand::SecureRandom;

const ROUNDS: NonZeroU32 = NonZeroU32::new(200_000).unwrap();
const DOMAIN: &[u8] = b"io.github.riyaniii.Conversations app lock\0";

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    (text.len() % 2 == 0)
        .then(|| (0..text.len()).step_by(2).map(|at| u8::from_str_radix(&text[at..at + 2], 16).ok()).collect())
        .flatten()
}

fn derive(salt: &[u8], code: &str) -> [u8; 32] {
    let mut input = DOMAIN.to_vec();
    input.extend_from_slice(code.as_bytes());
    let mut out = [0u8; 32];
    ring::pbkdf2::derive(ring::pbkdf2::PBKDF2_HMAC_SHA256, ROUNDS, salt, &input, &mut out);
    out
}

pub fn hash(code: &str) -> String {
    let mut salt = [0u8; 16];
    ring::rand::SystemRandom::new().fill(&mut salt).expect("the system has randomness");
    format!("{}${}", hex(&salt), hex(&derive(&salt, code)))
}

pub fn verify(stored: &str, code: &str) -> bool {
    let Some((salt, expected)) = stored.split_once('$') else {
        return false;
    };
    let (Some(salt), Some(expected)) = (unhex(salt), unhex(expected)) else {
        return false;
    };
    let mut input = DOMAIN.to_vec();
    input.extend_from_slice(code.as_bytes());
    ring::pbkdf2::verify(ring::pbkdf2::PBKDF2_HMAC_SHA256, ROUNDS, &salt, &input, &expected).is_ok()
}

pub fn acceptable(code: &str, pin: bool) -> bool {
    if pin {
        (4..=8).contains(&code.len()) && code.chars().all(|c| c.is_ascii_digit())
    } else {
        code.chars().count() >= 4
    }
}

pub const AFTER: [i32; 6] = [0, 1, 5, 15, 30, 60];

//! Solver for the ALTCHA v2 proof of work (PBKDF2/SHA-256) required at login
//! and when creating groups.

use crate::i18n as tr;
use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::{json, Value};
use sha2::Sha256;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

const TIMEOUT: Duration = Duration::from_secs(180);

fn hex(s: &str) -> Option<Vec<u8>> {
    if s.len() % 2 != 0 || !s.is_ascii() {
        return None;
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok())
        .collect()
}

fn to_hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// Solves the challenge and returns the value of the `X-Captcha-Token` header.
pub fn solve(challenge: &Value) -> Result<String, String> {
    let p = &challenge["parameters"];
    let algorithm = p["algorithm"].as_str().unwrap_or("");
    if algorithm != "PBKDF2/SHA-256" {
        return Err(tr::captcha_algorithm(algorithm));
    }
    let bad = || tr::captcha_invalid().to_string();
    let nonce = p["nonce"].as_str().and_then(hex).ok_or_else(bad)?;
    let salt = p["salt"].as_str().and_then(hex).ok_or_else(bad)?;
    let prefix = p["keyPrefix"].as_str().and_then(hex).ok_or_else(bad)?;
    let cost = p["cost"].as_u64().ok_or_else(bad)? as u32;
    let key_len = p["keyLength"].as_u64().unwrap_or(32).clamp(16, 64) as usize;

    let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(4)) as u32;
    let next = AtomicU32::new(0);
    let done = AtomicU32::new(0);
    let started = Instant::now();
    let (tx, rx) = mpsc::channel::<(u32, Vec<u8>)>();

    std::thread::scope(|scope| {
        for _ in 0..threads {
            let tx = tx.clone();
            scope.spawn(|| {
                let tx = tx;
                let mut password = nonce.clone();
                password.extend_from_slice(&[0; 4]);
                let mut key = vec![0u8; key_len];
                while done.load(Ordering::Relaxed) == 0 && started.elapsed() < TIMEOUT {
                    let counter = next.fetch_add(1, Ordering::Relaxed);
                    password[nonce.len()..].copy_from_slice(&counter.to_be_bytes());
                    pbkdf2::pbkdf2_hmac::<Sha256>(&password, &salt, cost, &mut key);
                    if key.starts_with(&prefix) {
                        done.store(1, Ordering::Relaxed);
                        let _ = tx.send((counter, key.clone()));
                    }
                }
            });
        }
    });

    let (counter, key) = rx
        .try_recv()
        .map_err(|_| tr::captcha_timeout().to_string())?;
    let token = json!({
        "challenge": { "parameters": p, "signature": challenge["signature"] },
        "solution": {
            "counter": counter,
            "derivedKey": to_hex(&key),
            "time": started.elapsed().as_millis() as u64,
        },
    });
    Ok(STANDARD.encode(token.to_string()))
}

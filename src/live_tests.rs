//! Checks against the server in `FLUXER_TEST_SERVER`, without credentials. Run on purpose:
//! `cargo test --target x86_64-pc-windows-msvc live -- --ignored --nocapture`

use crate::{api, gateway};
use std::sync::mpsc;
use std::time::{Duration, Instant};

fn server() -> String {
    std::env::var("FLUXER_TEST_SERVER").expect("set FLUXER_TEST_SERVER")
}

#[test]
#[ignore = "uses the network"]
fn live_login_passes_captcha() {
    let instance = api::discover(&server()).expect("discovery");
    let anon = api::Api::new(instance, String::new());
    let started = Instant::now();
    let error = match anon.login("nonexistent_test_user", "wrong-password-123") {
        Ok(_) => panic!("login should not work"),
        Err(e) => e.to_string(),
    };
    println!("captcha + login em {:?}: {error}", started.elapsed());
    assert!(!error.to_lowercase().contains("captcha"));
    assert!(!error.to_lowercase().contains("verification required"));
}

#[test]
#[ignore = "uses the network"]
fn live_gateway_rejects_bad_token() {
    let instance = api::discover(&server()).expect("discovery");
    let (tx, rx) = mpsc::channel();
    let _commands = gateway::spawn(instance.gateway, "flx_invalid_token".into(), move |e| {
        let _ = tx.send(match e {
            gateway::Event::AuthFailed => "auth_failed".to_string(),
            gateway::Event::Disconnected(why) => why,
            _ => "other".to_string(),
        });
    });
    let first = rx.recv_timeout(Duration::from_secs(40)).expect("no event");
    assert_eq!(first, "auth_failed");
}

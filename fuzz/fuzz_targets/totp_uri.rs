//! Feeds arbitrary text to the one-time-password parsers. They must never panic, and an accepted address
//! must survive being written out and read back.
#![no_main]

use libfuzzer_sys::fuzz_target;
use vault_core::Totp;

fuzz_target!(|data: &[u8]| {
    let text = String::from_utf8_lossy(data);

    if let Ok(totp) = Totp::from_uri(&text) {
        totp.validate().expect("accepted settings are valid");
        let back = Totp::from_uri(totp.to_uri().expose()).expect("an address we wrote must parse");
        assert_eq!(back, totp, "round trip");
        // Any moment in time works, including the extremes.
        for at in [0, 59, 1_700_000_000, u64::MAX / 2, u64::MAX] {
            let code = totp.code_at(at);
            assert_eq!(code.len(), usize::from(totp.digits));
            assert!(totp.seconds_remaining(at) >= 1);
        }
    }
    if let Ok(totp) = Totp::from_base32(&text) {
        totp.validate().expect("accepted settings are valid");
    }
});

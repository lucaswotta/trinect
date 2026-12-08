//! VeNCrypt from the server's version on: subtype list, TLS handshake
//! with the test CA, inner authentication.
#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| {
    trinect_rfb_fuzz::run(&trinect_rfb_fuzz::greeting(19), data, trinect_rfb_fuzz::config());
});

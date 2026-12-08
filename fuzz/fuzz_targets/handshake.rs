//! The whole server side from the version greeting on: version and
//! security negotiation, every security type and ServerInit.
#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| {
    trinect_rfb_fuzz::run(&[], data, trinect_rfb_fuzz::config());
});

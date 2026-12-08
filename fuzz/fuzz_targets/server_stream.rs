//! Server messages after the handshake: framebuffer updates with every
//! encoding and pseudo-encoding, colour maps, bells and clipboard text.
#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| {
    trinect_rfb_fuzz::run(&trinect_rfb_fuzz::server_init(64, 64), data, trinect_rfb_fuzz::config());
});

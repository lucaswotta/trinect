//! RSA-AES from the server's public key on; the first byte picks the type
//! among 5, 6, 129 and 130.
#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| {
    let Some((&pick, rest)) = data.split_first() else { return };
    let kind = [5, 6, 129, 130][usize::from(pick % 4)];
    trinect_rfb_fuzz::run(&trinect_rfb_fuzz::greeting(kind), rest, trinect_rfb_fuzz::config());
});

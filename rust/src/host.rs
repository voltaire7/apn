// What the engine asks of its host: the clock, chance and where output goes.
// Natively the operating system gives them; in a browser the page's script
// does (web/runtime.js), as the WebAssembly module's imports.

#[cfg(target_arch = "wasm32")]
mod page {
    #[link(wasm_import_module = "apn")]
    extern "C" {
        pub fn host_now() -> f64;
        pub fn host_random() -> f64;
        pub fn host_print(text: *const u8, len: usize, newline: u32);
    }
}

// The time, in milliseconds since 1970.
pub fn now_ms() -> i64 {
    #[cfg(target_arch = "wasm32")]
    return unsafe { page::host_now() } as i64;
    #[cfg(not(target_arch = "wasm32"))]
    return std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0);
}

// 32 bits of chance.
pub fn entropy() -> i64 {
    #[cfg(target_arch = "wasm32")]
    return (unsafe { page::host_random() } * 4294967296.0) as i64;
    #[cfg(not(target_arch = "wasm32"))]
    {
        use std::hash::{BuildHasher, Hasher};
        let mut h = std::collections::hash_map::RandomState::new().build_hasher();
        h.write_u64(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(0));
        (h.finish() & 0xffff_ffff) as i64
    }
}

// Text a program prints.
// Whether what is printed reaches a terminal, which shows colors.
pub fn colors() -> bool {
    #[cfg(target_arch = "wasm32")]
    return false;
    #[cfg(not(target_arch = "wasm32"))]
    {
        use std::io::IsTerminal;
        std::io::stdout().is_terminal()
    }
}
pub fn print(text: &str, newline: bool) {
    #[cfg(target_arch = "wasm32")]
    unsafe {
        page::host_print(text.as_ptr(), text.len(), newline as u32)
    };
    #[cfg(not(target_arch = "wasm32"))]
    {
        use std::io::Write;
        let mut out = std::io::stdout().lock();
        let _ = out.write_all(text.as_bytes());
        if newline {
            let _ = out.write_all(b"\n");
        }
        let _ = out.flush();
    }
}

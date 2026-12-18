//! One zero-import WebAssembly module. JS writes a JSON request, invokes the
//! interpreter synchronously, then copies the reply before the next call.
//! Rust owns the backing vector throughout, including allocation and cleanup.
use std::cell::RefCell;
#[cfg(all(feature = "playback", not(feature = "sessions")))]
mod playback;
#[cfg(not(any(feature = "sessions", feature = "playback", feature = "realtime")))]
mod player;
#[cfg(all(
    feature = "realtime",
    not(any(feature = "sessions", feature = "playback"))
))]
mod realtime;
#[cfg(feature = "sessions")]
mod session;
thread_local! {
    static BUFFER: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

#[unsafe(no_mangle)]
pub extern "C" fn input(length: u32) -> *mut u8 {
    #[cfg(feature = "sessions")]
    let limit = crate::room::MAX_RECORDING_BYTES;
    #[cfg(not(feature = "sessions"))]
    let limit = 4 * 1024 * 1024;
    if length as usize > limit {
        return std::ptr::null_mut();
    }
    BUFFER.with_borrow_mut(|buf| {
        buf.clear();
        buf.resize(length as usize, 0);
        buf.as_mut_ptr()
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn invoke(op: u32) -> usize {
    BUFFER.with_borrow_mut(|buf| {
        #[cfg(not(any(feature = "sessions", feature = "playback", feature = "realtime")))]
        let result = player::call(op, buf);
        #[cfg(all(
            feature = "realtime",
            not(any(feature = "sessions", feature = "playback"))
        ))]
        let result = realtime::call(op, buf);
        #[cfg(all(feature = "playback", not(feature = "sessions")))]
        let result = playback::call(op, buf);
        #[cfg(feature = "sessions")]
        let result = session::call(op, buf);
        buf.clear();
        match result {
            #[cfg(not(any(feature = "sessions", feature = "playback", feature = "realtime")))]
            Ok(frame) if op == 2 => serde_json::to_writer(&mut *buf, &frame.brief()),
            Ok(frame) => serde_json::to_writer(&mut *buf, &frame),
            Err(error) => {
                let mut result = serde_json::json!({"error":format!("{error:#}")});
                if let Some(location) = error.downcast_ref::<crate::language::Location>() {
                    result["location"] = serde_json::json!(location);
                }
                if let Some(invalid) = error.downcast_ref::<crate::play::FieldError>() {
                    result["field"] = serde_json::json!(invalid.field);
                }
                serde_json::to_writer(&mut *buf, &result)
            }
        }
        .expect("JSON in memory");
        buf.len()
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn output() -> *const u8 {
    BUFFER.with_borrow(|buf| buf.as_ptr())
}

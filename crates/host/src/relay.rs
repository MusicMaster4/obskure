use crate::stdio;
use obskure_bridge::frame::{read_frame, write_frame};
use obskure_bridge::pipe::PipeStream;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

/// Copies whole frames stdin to pipe and pipe to stdout until either side closes, sends
/// something too large, or fails. Returns once both directions have stopped.
pub fn run(pipe: PipeStream) {
    let closer = pipe.closer();
    let (mut from_app, mut to_app) = pipe.split();
    let stop = Arc::new(AtomicBool::new(false));

    let upstream = thread::spawn({
        let stop = stop.clone();
        let closer = closer.clone();
        move || {
            let mut input = stdio::stdin();
            while !stop.load(Ordering::SeqCst) {
                match read_frame(&mut *input) {
                    Ok(Some(frame)) if write_frame(&mut to_app, &frame).is_ok() => {}
                    _ => break,
                }
            }
            closer.close();
        }
    });

    let mut output = stdio::stdout();
    while let Ok(Some(frame)) = read_frame(&mut from_app) {
        if write_frame(&mut *output, &frame).is_err() {
            break;
        }
    }

    stop.store(true, Ordering::SeqCst);
    closer.close();
    // The upstream thread may sit in a read on stdin that only the browser can end.
    // Cancel it; if that fails, returning from main ends the process and the thread.
    if stdio::cancel_until_done(&upstream, Duration::from_secs(2)) {
        let _ = upstream.join();
    }
}

//! Waits for the card that have an end, whatever becomes of it.
//!
//! How long a list takes is the card's affair: a picture may take a second while a place is loaded, and a short limit would have its memory taken from
//! under it. So nobody gives up on a live device here. But a wait must not last for ever without a word, and one that ends because the device is gone
//! is none that went well:
//!
//! - Direct3D says of every fence of a lost device that it has come to the last number there is, which ends the wait. That is an error for whoever
//!   waited, not a list that is through.
//! - Every [`LOOK`] the device is asked whether it is still there, should nothing have told.
//! - A wait that takes long is written down with what it is for. (A queue that stands before a fence nobody signals is no hang to Windows: it
//!   resets nothing then, and nothing else would say what the game waits for.)
//!
//! The thread sleeps meanwhile; it asks twice a second at the most.
use std::cell::OnceCell;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Graphics::Direct3D12::{ID3D12Device, ID3D12Fence};
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};

use crate::d3d::err;

/// How often a wait looks up.
const LOOK: Duration = Duration::from_millis(500);
/// From when on a wait is long, for the log.
const LONG: Duration = Duration::from_secs(3);

struct Event(HANDLE);

impl Drop for Event {
    fn drop(&mut self) {
        // SAFETY: ours. (A fence that still has it holds on to the event itself.)
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// Until `fence` has come to `n`, for `what`. An error: the device is gone.
pub(super) fn until(fence: &ID3D12Fence, n: u64, what: &str) -> Result<(), String> {
    until_with(fence, n, what, LOOK, LONG, &mut |says| tracing::warn!("{says}"))
}

fn until_with(fence: &ID3D12Fence, n: u64, what: &str, look: Duration, long: Duration, tells: &mut dyn FnMut(String)) -> Result<(), String> {
    // SAFETY: a plain query.
    let done = || unsafe { fence.GetCompletedValue() };
    let mut now = done();
    if now < n {
        thread_local!(static WAKE: OnceCell<Option<Event>> = const { OnceCell::new() });
        now = WAKE.with(|wake| -> Result<u64, String> {
            // SAFETY: a plain creation.
            let wake = wake.get_or_init(|| unsafe { CreateEventW(None, false, false, None) }.ok().map(Event));
            let Some(Event(wake)) = wake else {
                // SAFETY: without an event the call itself waits; a lost device ends that, too.
                unsafe { fence.SetEventOnCompletion(n, HANDLE::default()) }.map_err(err(what))?;
                return Ok(done());
            };
            // SAFETY: an event of this thread's.
            unsafe { fence.SetEventOnCompletion(n, *wake) }.map_err(err(what))?;
            let (began, mut told) = (Instant::now(), false);
            loop {
                // SAFETY: as above.
                let woken = unsafe { WaitForSingleObject(*wake, look.as_millis() as u32) } == WAIT_OBJECT_0;
                // (What woke it may be an earlier wait's that ended without it.)
                let now = done();
                if now >= n {
                    if told {
                        tells(format!("PC renderer: {what}: the card came after {:.1} s", began.elapsed().as_secs_f32()));
                    }
                    return Ok(now);
                }
                if !woken {
                    there(fence).map_err(|why| format!("{what}: {why}"))?;
                }
                if !told && began.elapsed() >= long {
                    told = true;
                    tells(format!("PC renderer: {what}: waiting for the card for {:.1} s (it is at {now} of {n}); the device is there", began.elapsed().as_secs_f32()));
                }
            }
        })?;
    }
    if now == u64::MAX && n != u64::MAX {
        // (A fence can also have been told that number. Then the device says that it is well.)
        there(fence).map_err(|why| format!("{what}: {why}"))?;
    }
    Ok(())
}

/// Whether the fence's device is there.
fn there(fence: &ID3D12Fence) -> Result<(), String> {
    let mut device: Option<ID3D12Device> = None;
    // SAFETY: plain queries.
    unsafe {
        if fence.GetDevice(&mut device).is_err() {
            return Ok(());
        }
        device.map_or(Ok(()), |d| d.GetDeviceRemovedReason()).map_err(|why| format!("the card's device is gone ({:#010x})", why.code().0))
    }
}

#[cfg(test)]
mod tests {
    use windows::Win32::Graphics::Direct3D12::{D3D12_FENCE_FLAG_NONE, ID3D12Device5};
    use windows::core::Interface;

    use super::super::screen::tests::presentation_test_gpu;
    use super::*;

    fn fence(device: &ID3D12Device) -> ID3D12Fence {
        // SAFETY: a plain creation.
        unsafe { device.CreateFence(0, D3D12_FENCE_FLAG_NONE) }.unwrap()
    }

    #[test]
    fn a_wait_lasts_as_long_as_the_card_takes_and_says_so() {
        let Some(gpu) = presentation_test_gpu() else { return };
        let fence = fence(&gpu.device);
        let mut said = Vec::new();
        let ms = Duration::from_millis;
        // What is through is not waited for.
        until_with(&fence, 0, "nothing", ms(1), ms(0), &mut |s| said.push(s)).unwrap();
        assert!(said.is_empty());
        // Far longer than it looks up, and than it takes to be long: it is waited for, and told of once, and at the end.
        let (theirs, began) = (fence.clone(), Instant::now());
        // (A COM pointer of an object any thread may use.)
        struct Sent(ID3D12Fence);
        // SAFETY: fences are free-threaded.
        unsafe impl Send for Sent {}
        let sent = Sent(theirs);
        let signals = std::thread::spawn(move || {
            let sent = sent;
            std::thread::sleep(ms(20));
            // SAFETY: a fence of the test's. (Not yet the one.)
            unsafe { sent.0.Signal(4) }.unwrap();
            std::thread::sleep(ms(130));
            // SAFETY: as above.
            unsafe { sent.0.Signal(5) }.unwrap();
        });
        until_with(&fence, 5, "a test", ms(5), ms(50), &mut |s| said.push(s)).unwrap();
        assert!(began.elapsed() >= ms(150));
        signals.join().unwrap();
        assert_eq!(said.len(), 2, "{said:?}");
        assert!(said[0].contains("a test: waiting for the card") && said[0].contains("at 4 of 5") && said[1].contains("came after"), "{said:?}");
        // The last number there is says nothing of the device if the device is well.
        // SAFETY: as above.
        unsafe { fence.Signal(u64::MAX) }.unwrap();
        until(&fence, 6, "a test").unwrap();
    }

    /// Devices of one card are one and the same in a process: the other tests' would be gone, too. So this runs in a process of its own.
    #[test]
    fn a_lost_device_ends_every_wait_with_an_error() {
        const ALONE: &str = "CONGAC_TEST_LOSES_ITS_DEVICE";
        if std::env::var_os(ALONE).is_none() {
            let name = concat!(module_path!(), "::a_lost_device_ends_every_wait_with_an_error").split_once("::").unwrap().1;
            let run = std::process::Command::new(std::env::current_exe().unwrap()).args([name, "--exact", "--nocapture"]).env(ALONE, "1").output().unwrap();
            let said = String::from_utf8_lossy(&run.stdout).into_owned() + &String::from_utf8_lossy(&run.stderr);
            assert!(run.status.success() && said.contains("1 passed"), "{said}");
            return;
        }
        let Some(gpu) = presentation_test_gpu() else { return };
        let Ok(device) = gpu.device.cast::<ID3D12Device5>() else { return };
        let never = fence(&gpu.device);
        struct Sent(ID3D12Device5);
        // SAFETY: devices are free-threaded.
        unsafe impl Send for Sent {}
        let sent = Sent(device);
        let loses = std::thread::spawn(move || {
            let sent = sent;
            std::thread::sleep(Duration::from_millis(100));
            // SAFETY: the test's own device.
            unsafe { sent.0.RemoveDevice() };
        });
        let began = Instant::now();
        // Nobody signals it.
        let why = until(&never, 1, "a picture").unwrap_err();
        loses.join().unwrap();
        assert!(why.starts_with("a picture: the card's device is gone (0x887a"), "{why}");
        assert!(began.elapsed() < Duration::from_secs(5), "{:?}", began.elapsed());
        // And whoever comes later hears it at once.
        assert!(until(&never, 2, "another").is_err());
    }
}

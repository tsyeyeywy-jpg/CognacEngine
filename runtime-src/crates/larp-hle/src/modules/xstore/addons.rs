//! Optional Windows Store bridge for City. The launcher selects which
//! durables to request. Only Windows can supply the licence, never a file,
//! launch argument, folder, cached launcher result or a local purchase flag.
//! Product references from LarpMoreBetter 0.8.0 settings/lmb_config.rs.
use std::sync::{Mutex, mpsc};
use std::time::{Duration, Instant};
use windows::ApplicationModel::Package;
use windows::Services::Store::StoreContext;
use windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize};

const TITLE: &str = "9NL3WWNZLZZN";
const PRODUCTS: [&str; 2] = ["9PN4LLBR8RCH", "9PLVSSH8849X"];
const REQUESTS: [&str; 2] = ["COGNAC_REQUEST_ULTIMATE", "COGNAC_REQUEST_VICE_CITY"];
pub(super) static HANDLES: [u8; 2] = [1, 2];

fn product(sku: &str) -> Option<&str> {
    let (id, suffix) = sku.split_once('/')?;
    (id.len() == 12 && suffix.len() == 4 && suffix.bytes().all(|b| b.is_ascii_alphanumeric()))
        .then_some(id)
}

pub(super) fn selected(id: &str) -> Option<usize> {
    let index = PRODUCTS.iter().position(|item| *item == id)?;
    if crate::runtime::title().store_id != TITLE
        || std::env::var("COGNAC_SAFE_MODE").as_deref() == Ok("1")
        || std::env::var(REQUESTS[index]).as_deref() != Ok("1")
    {
        return None;
    }
    Some(index)
}

fn query() -> windows::core::Result<(&'static str, [bool; 2])> {
    // An unpackaged process has no Store identity. Do not query an unrelated
    // app's licences or infer a purchase from the presence of a package.
    let Ok(package) = Package::Current() else {
        return Ok(("unpackaged", [false; 2]));
    };
    if package.Id()?.Name()?.to_string_lossy() != "RockstarGamesInc.28872443D20A7" {
        return Ok(("different-package", [false; 2]));
    }
    let base = StoreContext::GetDefault()?.GetAppLicenseAsync()?.join()?;
    if !base.IsActive()?
        || base.IsTrial()?
        || product(&base.SkuStoreId()?.to_string_lossy()) != Some(TITLE)
    {
        return Ok(("no-title-license", [false; 2]));
    }
    let mut valid = [false; 2];
    let licenses = base.AddOnLicenses()?.First()?;
    while licenses.HasCurrent()? {
        let license = licenses.Current()?.Value()?;
        let sku = license.SkuStoreId()?.to_string_lossy();
        if let Some(i) = PRODUCTS.iter().position(|id| product(&sku) == Some(*id)) {
            valid[i] = license.IsActive()?;
        }
        licenses.MoveNext()?;
    }
    Ok(("checked", valid))
}

type Report = (&'static str, [bool; 2]);
static LAST: Mutex<Option<(Instant, Report)>> = Mutex::new(None);

fn check() -> Report {
    let mut cache = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((time, report)) = *cache
        && time.elapsed() < Duration::from_secs(10)
    {
        return report;
    }
    let (tx, rx) = mpsc::sync_channel(1);
    let _worker = std::thread::Builder::new()
        .name("city-store".into())
        .spawn(move || {
            // SAFETY: fresh MTA worker. All COM objects are dropped inside query.
            if unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.is_ok() {
                let result = query();
                // SAFETY: exactly one successful RoInitialize on this thread.
                unsafe { RoUninitialize() };
                let _ = tx.send(result.unwrap_or(("unavailable", [false; 2])));
            }
        });
    let report = rx
        .recv_timeout(Duration::from_millis(1800))
        .unwrap_or(("timeout", [false; 2]));
    tracing::info!(status = report.0, "City Store: license check");
    *cache = Some((Instant::now(), report));
    report
}

pub(super) fn active(index: usize) -> bool {
    check().1[index]
}

pub fn store_status() -> String {
    let (status, [ultimate, vice]) = check();
    format!("store={status} ultimate={ultimate} vice={vice}")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sku_requires_the_exact_product_and_a_real_sku_suffix() {
        assert_eq!(product("9PN4LLBR8RCH/0010"), Some(PRODUCTS[0]));
        assert_eq!(product("9PLVSSH8849X/0001"), Some(PRODUCTS[1]));
        for bad in [
            "",
            "9PN4LLBR8RCH",
            "9PN4LLBR8RCH/",
            "9PN4LLBR8RCH/0001/x",
            "9PN4LLBR8RCHX/0001",
        ] {
            assert_eq!(product(bad), None);
        }
        assert_eq!(selected("OTHER"), None);
    }
}

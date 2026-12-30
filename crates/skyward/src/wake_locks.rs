//! The NXP secure-element HAL acquires Android suspend locks during startup.
//! Recovery owns the sleep loop, so it also owns the guards behind these
//! binder handles. Never replace a running stock suspend service.

use anyhow::{Context, Result};
use skyward_binder::driver::Binder;
use skyward_binder::parcel::{Parcel, Reader};
use skyward_binder::serve::{Object, Objects};
use skyward_binder::service;
use skyward_binder::status::{self, Refusal};
use skyward_sys::sleep::WakeLock;
use std::sync::{Arc, Mutex, Weak};

pub const SERVICE: &str = "android.system.suspend.ISystemSuspend/default";
// Frozen android.system.suspend AIDL v1, shared by both interfaces.
const HASH: &str = "082a58c2505b703702f34ab8abcb1d1b5e890be4";

struct Suspend(Weak<Objects<Binder>>);
struct Held(Mutex<Option<WakeLock>>);

impl Object<Binder> for Suspend {
    fn interface(&self) -> &'static str {
        "android.system.suspend.ISystemSuspend"
    }
    fn version(&self) -> i32 {
        1
    }
    fn hash(&self) -> &'static str {
        HASH
    }

    fn call(&self, _: &Binder, code: u32, read: &mut Reader) -> Result<Option<Parcel>, Refusal> {
        if code != 1 {
            return Ok(None);
        }
        // acquireWakeLock(PARTIAL | FULL, name). Neither kind allows sleep.
        let kind = read
            .i32()
            .map_err(|_| Refusal::illegal_argument("missing wake lock type"))?;
        if !matches!(kind, 0 | 1) {
            return Err(Refusal::illegal_argument("invalid wake lock type"));
        }
        read.string()
            .map_err(|_| Refusal::illegal_argument("missing wake lock name"))?;
        let objects = self
            .0
            .upgrade()
            .ok_or_else(|| Refusal::illegal_state("service stopped"))?;
        let handle = objects.lend(Arc::new(Held(Mutex::new(Some(WakeLock::acquire())))));
        let mut answer = status::went_through();
        answer.object(handle);
        Ok(Some(answer))
    }
}

impl Object<Binder> for Held {
    fn interface(&self) -> &'static str {
        "android.system.suspend.IWakeLock"
    }
    fn version(&self) -> i32 {
        1
    }
    fn hash(&self) -> &'static str {
        HASH
    }

    fn call(&self, _: &Binder, code: u32, _: &mut Reader) -> Result<Option<Parcel>, Refusal> {
        if code != 1 {
            return Ok(None);
        }
        // release() is idempotent. Binder dropping the last reference also
        // drops the guard if the HAL dies without explicitly releasing it.
        self.0
            .lock()
            .map_err(|_| Refusal::illegal_state("wake lock unavailable"))?
            .take();
        Ok(Some(status::went_through()))
    }
}

pub fn start() -> Result<()> {
    let objects = Arc::new(Objects::default());
    let binder = Arc::new(Binder::serving(objects.clone())?);
    if service::find(&binder, SERVICE)?.is_some() {
        return Ok(());
    }
    let handle = objects.keep(Arc::new(Suspend(Arc::downgrade(&objects))));
    service::add(&binder, SERVICE, handle).context("register Android suspend service for Weaver")?;
    std::thread::Builder::new()
        .name("wake-locks".into())
        .spawn(move || {
            let Err(error) = binder.serve();
            let _ = skyward_sys::kmsg(&format!("wake-lock service stopped: {error:#}"));
        })
        .context("start the wake-lock service thread")?;
    Ok(())
}

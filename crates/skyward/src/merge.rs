//! Merging an update into the slot the phone runs from, as libsnapshot
//! follows a merge: started where it has not begun, then looked at every
//! two seconds until it ends, the bootloader told where it stands through
//! the phone's own boot control. On a thread of its own for the screen.

use anyhow::{bail, ensure, Context, Result};
use skyward_binder::driver::Binder;
use skyward_sys::worker::Worker;
use skyward_vab::boot::BootControl;
use skyward_ui::app::PostMerge;
use skyward_vab::{BootSlots, Merge, Slot, Standing};
use std::os::fd::RawFd;
use std::thread;
use std::time::Duration;

/// How often a merge under way is looked at, as libsnapshot looks.
const LOOK_EVERY: Duration = Duration::from_secs(2);

/// Only a successful A/B install can schedule work for its target slot.
pub fn after_install(target: Slot) -> Result<PostMerge> {
    let source = skyward_vab::current_slot()?.context("no boot slot")?;
    let state = skyward_vab::standing(target)?;
    let (binder, hardware) = (Binder::open()?, Binder::hardware()?);
    let slots = BootControl::open(&binder, &hardware)?.slots()?;
    plan(source, target, slots, state, skyward_vab::snapshots_mapped)
}

fn plan(source: Slot, target: Slot, slots: BootSlots, state: Standing, mapped: impl FnOnce(Slot) -> Result<bool>) -> Result<PostMerge> {
    ensure!(source.other() == target, "unexpected update slot");
    ensure!(slots.active == target && slots.bootable[target.number() as usize], "slot {} is not ready to boot", target.letter());
    match state {
        Standing::None | Standing::Merged => Ok(PostMerge::None),
        Standing::Compressed => Ok(PostMerge::Android),
        Standing::Waiting => Ok(if mapped(target)? { PostMerge::Running } else { PostMerge::Android }),
        other => bail!("unexpected snapshot state {other:?}"),
    }
}

/// Merge the update into `slot`, starting the merge first where `start`,
/// and follow it to its end, `each` told how every look at it went.
/// /metadata is writable while it runs, and read-only again after.
pub fn run(slot: Slot, start: bool, each: &mut dyn FnMut(&Merge)) -> Result<Merge> {
    let (binder, hardware) = (Binder::open()?, Binder::hardware()?);
    let control = BootControl::open(&binder, &hardware)?;
    let tell = |status| control.set_merge_status(status);
    skyward_vab::metadata_writable(true).context("make /metadata writable to merge the update")?;
    let merged = (|| -> Result<Merge> {
        if start {
            skyward_vab::start_merge(slot, &tell)?;
        }
        loop {
            let merge = skyward_vab::check_merge(slot, &tell)?;
            each(&merge);
            if !matches!(merge, Merge::Going(_)) {
                return Ok(merge);
            }
            thread::sleep(LOOK_EVERY);
        }
    })();
    let back = skyward_vab::metadata_writable(false).context("make /metadata read-only again");
    let merge = merged?;
    back?;
    Ok(merge)
}

pub enum Event {
    /// How a look at the merge went.
    Looked(Merge),
    /// The merge could not be started or followed, and why.
    Failed(String),
}

/// A merge followed on a thread of its own.
pub struct Merger {
    /// The screen lets it go once the merge has ended.
    worker: Worker<Event>,
}

impl Merger {
    /// Follow the merge into `slot` as [`run`] does, starting it first where
    /// `start`.
    pub fn start(slot: Slot, start: bool) -> Result<Merger> {
        let worker = Worker::start("merge", move |tell| {
            let result = run(slot, start, &mut |merge| {
                if matches!(merge, Merge::Going(_)) {
                    tell.tell(Event::Looked(*merge));
                }
            });
            // A terminal event also confirms that /metadata is read-only again.
            tell.tell(match result {
                Ok(look) => Event::Looked(look),
                Err(e) => Event::Failed(format!("{e:#}")),
            });
        })?;
        Ok(Merger { worker })
    }

    /// Readable while events wait.
    pub fn fd(&self) -> RawFd {
        self.worker.fd()
    }

    /// The events since the last call.
    pub fn events(&self) -> Vec<Event> {
        self.worker.events()
    }

    /// Whether the merge is no longer followed: it ended, or failed.
    pub fn ended(&self) -> bool {
        self.worker.ended()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_mapped_kernel_snapshots_on_the_next_bootable_slot_merge() {
        let slots = BootSlots { active: Slot::B, bootable: [true, true], successful: [true, false] };
        let check = |state, mapped| plan(Slot::A, Slot::B, slots, state, |slot| Ok(slot == Slot::B && mapped));
        assert_eq!(check(Standing::Waiting, true).unwrap(), PostMerge::Running);
        assert_eq!(check(Standing::Waiting, false).unwrap(), PostMerge::Android);
        assert_eq!(check(Standing::Compressed, true).unwrap(), PostMerge::Android);
        assert_eq!(check(Standing::None, true).unwrap(), PostMerge::None);
        assert!(check(Standing::Unknown, true).is_err());
        let blocked = |target, slots| plan(Slot::A, target, slots, Standing::Waiting, |_| panic!("unsafe slot")).is_err();
        assert!(blocked(Slot::B, BootSlots { bootable: [true, false], ..slots }));
        assert!(blocked(Slot::B, BootSlots { active: Slot::A, ..slots }));
        assert!(blocked(Slot::A, BootSlots { active: Slot::A, ..slots }));
    }
}

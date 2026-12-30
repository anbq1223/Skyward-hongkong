//! One fixed-size write with readback. Only an exact copy of the expected
//! original can be replaced. A short write or failed readback triggers repair.
use std::io::{self, Read, Seek, SeekFrom, Write};

const STOCK_4K: &str = "6.18.21-android17-5-gcc605bc198b7-mi-4k";

pub(crate) fn accepts_lkm(release: &str, page_size: i64) -> bool {
    page_size == 4096 && release.trim() == STOCK_4K
}

pub(crate) trait Partition: Read + Write + Seek {
    fn sync(&mut self) -> io::Result<()>;
}

impl Partition for std::fs::File {
    fn sync(&mut self) -> io::Result<()> {
        self.sync_all()
    }
}

fn check(device: &mut impl Partition, expected: &[u8]) -> io::Result<()> {
    device.seek(SeekFrom::Start(0))?;
    let mut buffer = [0; 16 * 1024];
    for chunk in expected.chunks(buffer.len()) {
        let read = &mut buffer[..chunk.len()];
        device.read_exact(read)?;
        if read != chunk {
            return Err(io::Error::other("init_boot content mismatch"));
        }
    }
    Ok(())
}

fn write_checked(device: &mut impl Partition, data: &[u8]) -> io::Result<()> {
    device.rewind()?;
    device.write_all(data)?;
    device.sync()?;
    check(device, data)
}

pub(crate) fn replace(device: &mut impl Partition, before: &[u8], after: &[u8]) -> io::Result<()> {
    if before.len() != after.len() || before == after {
        return Err(io::Error::other("invalid replacement"));
    }
    check(device, before)?;
    if let Err(error) = write_checked(device, after) {
        return match write_checked(device, before) {
            Ok(()) => Err(io::Error::other(format!(
                "已回滚到操作前的 init_boot / Previous image restored: {error}"
            ))),
            Err(repair) => Err(io::Error::other(format!(
                "恢复失败，请勿重启系统 / Restore init_boot before booting Android: {repair} ({error})"
            ))),
        };
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    type Disk = Cursor<Vec<u8>>;

    impl Partition for Disk {
        fn sync(&mut self) -> io::Result<()> {
            // Inject a device that corrupts the first byte on the attempted write.
            if self.get_ref()[0] == 9 {
                self.get_mut()[0] = 0;
            }
            Ok(())
        }
    }

    #[test]
    fn page_size_and_release_must_both_match() {
        assert!(accepts_lkm(STOCK_4K, 4096));
        assert!(!accepts_lkm(STOCK_4K, 16384));
        assert!(!accepts_lkm("6.18.21-android17-5-other", 4096));
    }

    #[test]
    fn refuses_a_changed_partition_or_wrong_length() {
        let mut disk = Disk::new(vec![1; 8]);
        assert!(replace(&mut disk, &[1; 8], &[2; 7]).is_err());
        assert!(replace(&mut disk, &[3; 8], &[2; 8]).is_err());
        assert!(replace(&mut disk, &[1; 8], &[1; 8]).is_err());
        assert_eq!(disk.into_inner(), [1; 8]);
    }

    #[test]
    fn writes_and_verifies_or_rolls_back() {
        let mut disk = Disk::new(vec![1; 32769]);
        let original = vec![1; 32769];
        let next = vec![2; 32769];
        replace(&mut disk, &original, &next).unwrap();
        assert_eq!(*disk.get_ref(), next);
        let failure = replace(&mut disk, &next, &vec![9; 32769]).unwrap_err();
        assert!(failure.to_string().contains("Previous image restored"));
        assert_eq!(*disk.get_ref(), next);
    }
}

use sha2::{Digest, Sha256};
use skyward_lp::{
    ATTR_READONLY, ATTR_UPDATED, BlockDevice, Extent, Geometry, Group, HEADER_FLAG_VIRTUAL_AB_DEVICE, Metadata, Partition, write,
};
use std::io::Read;

pub(super) const PRIMARY_GEOMETRY: usize = 4096;
pub(super) const BACKUP_GEOMETRY: usize = 8192;
pub(super) const SUPER_SIZE: u64 = 9_663_676_416;

/// Synthetic sparse super. Exercise one fragmented group with a single
/// free interval, without storing any vendor partition dump in the tree.
pub(super) fn fixture() -> &'static [u8] {
    static BYTES: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();
    BYTES.get_or_init(|| {
        let mut data = vec![0u8; 12288 + 6 * 65536];
        let mut geo = [0u8; 52];
        geo[..4].copy_from_slice(&0x616c4467u32.to_le_bytes());
        geo[4..8].copy_from_slice(&52u32.to_le_bytes());
        geo[40..44].copy_from_slice(&65536u32.to_le_bytes());
        geo[44..48].copy_from_slice(&3u32.to_le_bytes());
        geo[48..].copy_from_slice(&4096u32.to_le_bytes());
        let digest = Sha256::digest(geo);
        geo[8..40].copy_from_slice(&digest);
        for start in [PRIMARY_GEOMETRY, BACKUP_GEOMETRY] {
            data[start..start + geo.len()].copy_from_slice(&geo);
        }
        let part = |name: &str, spans: &[(u64, u64)]| {
            let cow = name.ends_with("-cow");
            Partition {
                name: name.into(),
                group: if cow { 2 } else { 1 },
                attributes: if cow { 0 } else { ATTR_READONLY | ATTR_UPDATED },
                extents: spans
                    .iter()
                    .map(|&(sectors, sector)| Extent::Linear {
                        sectors,
                        device: 0,
                        sector,
                    })
                    .collect(),
            }
        };
        let mut md = Metadata {
            geometry: Geometry {
                metadata_max_size: 65536,
                metadata_slot_count: 3,
                logical_block_size: 4096,
            },
            major_version: 10,
            minor_version: 2,
            header_flags: HEADER_FLAG_VIRTUAL_AB_DEVICE,
            partitions: vec![
                part("odm_b", &[(4_078_120, 2048), (112, 13_325_368), (208, 13_319_960)]),
                part("product_b", &[(9_239_792, 4_080_168)]),
                part("system_b", &[(1_765_248, 13_392_312), (15_136, 13_325_480), (8, 13_320_168)]),
                part("system_dlkm_b", &[(680, 15_157_560)]),
                part("system_ext_b", &[(1_590_240, 15_158_240), (37_408, 13_340_616), (8, 13_320_176)]),
                part("vendor_b", &[(1_500_496, 16_748_480), (8, 13_378_024)]),
                part("vendor_dlkm_b", &[(81_088, 18_248_976), (32, 13_378_032), (8, 13_320_184)]),
                part("mi_ext_b", &[(376, 18_330_064), (14_248, 13_378_064), (85_056, 18_330_440)]),
                part("odm_b-cow", &[(458_872, 18_415_496)]),
            ],
            groups: vec![
                Group {
                    name: "default".into(),
                    maximum_size: 0,
                },
                Group {
                    name: "dynamic_b".into(),
                    maximum_size: 9_653_190_656,
                },
                Group {
                    name: "cow".into(),
                    maximum_size: 0,
                },
            ],
            block_devices: vec![BlockDevice {
                partition_name: "super".into(),
                first_logical_sector: 2048,
                alignment: 4096,
                alignment_offset: 0,
                size: SUPER_SIZE,
            }],
            damaged: Vec::new(),
        };
        let path = std::env::temp_dir().join(format!("skyward-lp-synthetic-{}", std::process::id()));
        let mut tmp = std::fs::File::create_new(&path).unwrap();
        std::io::Write::write_all(&mut tmp, &data).unwrap();
        tmp.set_len(SUPER_SIZE).unwrap();
        drop(tmp);
        write(&path, &md, &[1]).unwrap();
        md.groups[1].name = "dynamic_a".into();
        md.partitions = vec![part("system_a", &[(4096, 2048)]), part("odm_a-cow", &[(512, 6144)])];
        write(&path, &md, &[0]).unwrap();
        md.partitions.clear();
        write(&path, &md, &[2]).unwrap();
        std::fs::File::open(&path).unwrap().read_exact(&mut data).unwrap();
        std::fs::remove_file(path).unwrap();
        data
    })
}

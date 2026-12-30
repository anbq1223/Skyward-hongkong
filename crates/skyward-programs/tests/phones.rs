//! Service discovery on a synthetic vendor and ODM tree.
use skyward_programs::phone::{Happens, Partition, Phone};
use std::collections::HashMap;

#[test]
fn a_program_its_partition_does_not_carry_is_not_one_the_phone_runs() {
    let tree = tempfile::tempdir().unwrap();
    let (vendor, odm) = (tree.path().join("vendor"), tree.path().join("odm"));
    for folder in [vendor.join("etc/init"), vendor.join("bin"), odm.join("bin")] {
        std::fs::create_dir_all(folder).unwrap();
    }
    let script = "service there /vendor/bin/there\n    class hal\n\
                  service gone /vendor/bin/gone\n    class hal\n\
                  service linked /vendor/odm/bin/linked\n    class hal\n\
                  service elsewhere /system/bin/elsewhere\n    class hal\n";
    std::fs::write(vendor.join("etc/init/programs.rc"), script).unwrap();
    std::fs::write(vendor.join("bin/there"), b"").unwrap();
    std::fs::write(odm.join("bin/linked"), b"").unwrap();
    let partitions = vec![
        Partition {
            name: "vendor".into(),
            mounted: "/vendor".into(),
            at: vendor,
        },
        Partition {
            name: "odm".into(),
            mounted: "/odm".into(),
            at: odm,
        },
    ];
    let phone = Phone::read(partitions, HashMap::new(), None).unwrap();
    let runs = |name: &str| phone.runs(phone.programs.iter().find(|p| p.name == name).unwrap());
    assert_eq!(runs("there"), Happens::Yes);
    assert_eq!(runs("gone"), Happens::No);
    assert_eq!(
        runs("linked"),
        Happens::Yes,
        "on the odm partition, which the vendor partition links to"
    );
    assert_eq!(runs("elsewhere"), Happens::No, "on a partition that is not read");
    let linked = phone.programs.iter().find(|p| p.name == "linked").unwrap();
    assert_eq!(phone.started_from(&linked.path), "/odm/bin/linked");
}

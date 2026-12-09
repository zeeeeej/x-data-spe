use super::*;

fn device(id: &str, address: &str) -> Device {
    Device {
        id: id.into(),
        name: "X-Dota test".into(),
        platform: "test".into(),
        fingerprint: id.into(),
        addresses: vec![address.into()],
        trusted: false,
        online: true,
        protocol_version: 1,
    }
}

#[test]
fn old_name_removal_does_not_hide_a_renamed_device() {
    let mut entries = DiscoveredDevices::default();
    entries.resolved("original".into(), device("peer", "192.168.50.192:51055"));
    entries.resolved("renamed".into(), device("peer", "192.168.50.192:51056"));
    entries.removed("original");
    assert!(entries.devices["peer"].online);
    assert_eq!(entries.devices["peer"].addresses, ["192.168.50.192:51056"]);
    entries.removed("original");
    assert!(entries.devices["peer"].online);
    entries.removed("renamed");
    assert!(!entries.devices["peer"].online);
}

#[test]
fn multiple_instances_keep_only_live_addresses_and_separate_identities() {
    let mut entries = DiscoveredDevices::default();
    entries.resolved("wifi".into(), device("peer", "192.168.50.192:51055"));
    entries.resolved("ethernet".into(), device("peer", "192.168.50.193:51055"));
    entries.resolved("alias".into(), device("peer", "192.168.50.192:51055"));
    assert_eq!(entries.devices["peer"].addresses.len(), 2);
    entries.removed("ethernet");
    assert_eq!(entries.devices["peer"].addresses, ["192.168.50.192:51055"]);
    entries.resolved("wifi".into(), device("other", "192.168.50.194:51055"));
    assert!(entries.devices["peer"].online);
    entries.removed("alias");
    assert!(!entries.devices["peer"].online);
    assert!(entries.devices["other"].online);
    assert_eq!(entries.devices["other"].addresses, ["192.168.50.194:51055"]);
}

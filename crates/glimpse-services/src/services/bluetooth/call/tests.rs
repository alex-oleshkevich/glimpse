use super::*;

#[test]
fn the_discovery_filter_names_the_transport_and_nothing_else() {
    let filter = filter();

    assert_eq!(filter.len(), 1);
    assert_eq!(filter.get("Transport"), Some(&Value::from("auto")));
}

#[test]
fn a_device_is_forgotten_by_the_adapter_in_its_own_path() {
    assert_eq!(
        owner("/org/bluez/hci1/dev_11_22_33_44_55_66"),
        "/org/bluez/hci1"
    );
}

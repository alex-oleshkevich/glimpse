use std::collections::BTreeSet;

use super::*;

fn group(entries: Vec<(&str, Value<'_>)>) -> Group {
    let mut group = Group::new();
    for (key, value) in entries {
        set(&mut group, key, value);
    }
    group
}

fn address(address: &str, prefix: u32) -> Group {
    group(vec![("address", address.into()), ("prefix", prefix.into())])
}

fn saved() -> nm::Settings {
    let addresses = vec![address("10.0.0.2", 24), address("10.0.0.3", 24)];
    HashMap::from([
        (
            "connection".to_owned(),
            group(vec![
                ("id", "Birch".into()),
                ("type", "802-11-wireless".into()),
                ("metered", 2i32.into()),
            ]),
        ),
        (
            "802-11-wireless".to_owned(),
            group(vec![
                ("ssid", b"Birch".to_vec().into()),
                (MAC, "random".into()),
                ("mac-address-randomization", 2u32.into()),
            ]),
        ),
        (
            IPV4.to_owned(),
            group(vec![
                ("method", "manual".into()),
                ("address-data", addresses.into()),
                ("addresses", vec![vec![1u32, 24, 0]].into()),
                ("gateway", "10.0.0.1".into()),
                ("dns-data", vec!["9.9.9.9"].into()),
                ("dns", vec![151_587_081u32].into()),
                ("dns-search", vec!["example.com"].into()),
                ("route-data", vec![address("10.9.0.0", 16)].into()),
                ("routes", vec![vec![1u32, 16, 0, 0]].into()),
            ]),
        ),
        (
            IPV6.to_owned(),
            group(vec![
                ("method", "auto".into()),
                ("dns-data", vec!["2620:fe::fe"].into()),
                ("ignore-auto-dns", true.into()),
            ]),
        ),
    ])
}

fn keys(settings: &nm::Settings, other: &nm::Settings) -> BTreeSet<String> {
    let differs = |group: &String, key: &String, value: &OwnedValue| {
        other.get(group).and_then(|entries| entries.get(key)) != Some(value)
    };
    let settings = settings.iter();
    let found = settings.flat_map(|(group, entries)| {
        let entries = entries.iter();
        let entries = entries.filter(move |(key, value)| differs(group, key, value));
        entries.map(move |(key, _)| format!("{group}.{key}"))
    });
    found.collect()
}

fn edited(settings: &nm::Settings, change: impl Fn(&mut Options)) -> nm::Settings {
    let from = read(settings);
    let mut to = from.clone();
    change(&mut to);
    let mut after = settings.clone();
    apply(&mut after, &Change::Addresses { from, to });
    after
}

#[test]
fn a_saved_connection_reads_as_what_it_is() {
    let options = read(&saved());
    let servers = ["9.9.9.9", "2620:fe::fe"].map(|server| server.parse().expect("an address"));
    let expected = Options {
        autoconnect: true,
        metered: Some(false),
        ipv4: Method::Manual,
        address: Some((Ipv4Addr::new(10, 0, 0, 2), 24)),
        gateway: Some(Ipv4Addr::new(10, 0, 0, 1)),
        auto_dns: false,
        dns: servers.to_vec(),
        ipv6: Method::Automatic,
        mac: Mac::Random,
    };
    assert_eq!(options, expected);

    let bare = Options {
        autoconnect: true,
        auto_dns: true,
        ..Options::default()
    };
    assert_eq!(read(&nm::Settings::new()), bare);
}

#[test]
fn an_edit_always_drops_the_old_form_networkmanager_would_prefer() {
    let before = saved();
    let after = edited(&before, |_| {});
    let legacy = ["ipv4.addresses", "ipv4.dns", "ipv4.routes"].map(str::to_owned);
    assert_eq!(keys(&before, &after), BTreeSet::from(legacy));
    assert!(keys(&after, &before).is_empty());

    for change in [Change::Autoconnect(true), Change::Metered(true)] {
        let mut after = before.clone();
        apply(&mut after, &change);
        assert!(!after[IPV4].contains_key("addresses"));
    }
}

#[test]
fn every_field_writes_only_its_own_keys() {
    type Edit = (fn(&mut Options), &'static [&'static str]);
    let edits: [Edit; 7] = [
        (
            |to| to.address = Some((Ipv4Addr::new(10, 0, 0, 9), 16)),
            &["ipv4.address-data"],
        ),
        (|to| to.gateway = None, &["ipv4.gateway"]),
        (
            |to| to.dns.truncate(1),
            &["ipv4.ignore-auto-dns", "ipv6.dns-data"],
        ),
        (
            |to| to.auto_dns = true,
            &["ipv4.ignore-auto-dns", "ipv6.ignore-auto-dns"],
        ),
        (
            |to| to.mac = Mac::Stable,
            &[
                "802-11-wireless.assigned-mac-address",
                "802-11-wireless.mac-address-randomization",
            ],
        ),
        (
            |to| to.mac = Mac::Default,
            &[
                "802-11-wireless.assigned-mac-address",
                "802-11-wireless.mac-address-randomization",
            ],
        ),
        (
            |to| to.ipv6 = Method::Off,
            &["ipv6.dns-data", "ipv6.ignore-auto-dns", "ipv6.method"],
        ),
    ];
    let before = edited(&saved(), |_| {});
    for (change, expected) in edits {
        let after = edited(&before, change);
        let changed: BTreeSet<_> = &keys(&before, &after) | &keys(&after, &before);
        let expected = expected.iter().map(|key| (*key).to_owned()).collect();
        assert_eq!(changed, expected);
        let mut wanted = read(&before);
        change(&mut wanted);
        if wanted.ipv6 != Method::Off {
            assert_eq!(read(&after), wanted);
        }
    }
}

#[test]
fn an_address_keeps_its_neighbors_and_goes_with_the_manual_method() {
    let moved = edited(&saved(), |to| {
        to.address = Some((Ipv4Addr::new(10, 0, 0, 9), 24));
    });
    let all = addresses(moved.get(IPV4));
    assert_eq!(all, [address("10.0.0.9", 24), address("10.0.0.3", 24)]);

    let automatic = edited(&saved(), |to| to.ipv4 = Method::Automatic);
    let ipv4 = &automatic[IPV4];
    assert_eq!(text(Some(ipv4), "method"), Some("auto"));
    assert!(!ipv4.contains_key("address-data") && !ipv4.contains_key("gateway"));
    assert!(ipv4.contains_key("route-data") && ipv4.contains_key("dns-search"));
}

#[test]
fn settings_this_page_does_not_know_stay_as_they_are() {
    let mut before = edited(&saved(), |_| {});
    let ipv4 = before.get_mut(IPV4).expect("a group");
    set(ipv4, "method", "link-local");
    let wireless = before.get_mut("802-11-wireless").expect("a group");
    set(wireless, MAC, "02:00:00:00:00:01");
    let options = read(&before);
    assert_eq!((options.ipv4, options.mac), (Method::Other, Mac::Other));

    let after = edited(&before, |to| to.ipv6 = Method::Off);
    assert_eq!(after[IPV4], before[IPV4]);
    assert_eq!(after["802-11-wireless"], before["802-11-wireless"]);
}

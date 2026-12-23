use glimpse_services::{
    KdeconnectActions, KdeconnectDevice, KdeconnectDeviceType, KdeconnectPairState,
};

use super::*;

fn state(ring: bool, send_clipboard: bool) -> KdeconnectState {
    KdeconnectState {
        running: true,
        devices: vec![KdeconnectDevice {
            id: KdeconnectDeviceId::new("abc"),
            name: "Pixel".to_owned(),
            kind: KdeconnectDeviceType::Phone,
            reachable: true,
            pair: KdeconnectPairState::Paired,
            battery: None,
            actions: KdeconnectActions {
                ring,
                send_clipboard,
                ..Default::default()
            },
        }],
    }
}

#[test]
fn phone_rows_offer_ring_and_send_per_device() {
    let ring = rows(&state(true, false));
    assert_eq!(ring.len(), 1);
    assert_eq!(ring[0].title, "Ring Pixel");
    assert_eq!(ring[0].key, "ring:abc");

    let both = rows(&state(true, true));
    assert_eq!(both.len(), 2);
    assert_eq!(both[1].title, "Send clipboard to Pixel");

    assert_eq!(start_rows(state(true, false))[0].relevance, 60.0);
    let mut offline = state(true, false);
    offline.devices[0].reachable = false;
    assert!(start_rows(offline).is_empty());

    assert!(rows(&state(false, false)).is_empty());
    assert_eq!(
        target("send:abc"),
        Some((
            KdeconnectDeviceId::new("abc"),
            KdeconnectAction::SendClipboard
        ))
    );
}

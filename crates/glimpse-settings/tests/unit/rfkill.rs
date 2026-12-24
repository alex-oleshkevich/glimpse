use super::*;

struct Device(Vec<Vec<u8>>);

impl Read for Device {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if self.0.is_empty() {
            return Err(ErrorKind::WouldBlock.into());
        }
        let event = self.0.remove(0);
        buffer[..event.len()].copy_from_slice(&event);
        Ok(event.len())
    }
}

fn event(index: u8, kind: u8, change: u8, soft: u8, hard: u8) -> Vec<u8> {
    vec![index, 0, 0, 0, kind, change, soft, hard, 0]
}

fn after(events: &[Vec<u8>]) -> Radios {
    let mut switches = Switches::default();
    let mut device = Device(events.to_vec());
    switches.read(&mut device).expect("every event");
    switches.radios()
}

#[test]
fn airplane_mode_is_every_radio_off() {
    let on = [event(0, BLUETOOTH, 0, 0, 0), event(1, WIFI, 0, 0, 0)];
    let radios = after(&on);
    assert_eq!((radios.wifi, radios.kinds), (true, 2));
    assert!(!radios.off && !radios.bluetooth);

    let mut events = on.to_vec();
    events.push(event(1, WIFI, 2, 1, 0));
    assert!(!after(&events).off);
    events.push(event(0, BLUETOOTH, 2, 1, 0));
    let off = after(&events);
    assert!(off.off && off.bluetooth);
    events.push(event(1, WIFI, 2, 0, 0));
    let wifi = after(&events);
    assert!(!wifi.off && wifi.bluetooth);
}

#[test]
fn a_radio_that_goes_is_forgotten_and_none_is_not_airplane_mode() {
    let radios = after(&[event(3, WIFI, 0, 1, 0), event(3, WIFI, REMOVED, 0, 0)]);
    assert_eq!((radios.wifi, radios.kinds, radios.off), (false, 0, false));
}

#[test]
fn bluetooth_behind_a_switch_on_the_computer_cannot_be_unblocked() {
    let radios = after(&[event(0, BLUETOOTH, 0, 1, 1)]);
    assert!(radios.off && !radios.bluetooth);
}

#[test]
fn a_device_that_ends_stops_the_reader() {
    let mut switches = Switches::default();
    assert!(switches.read(&mut io::empty()).is_err());
}

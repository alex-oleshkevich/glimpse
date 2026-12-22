use std::net::Ipv4Addr;
use std::rc::Rc;

use adw::prelude::*;

const MANUAL: u32 = 1;

pub struct Ip {
    pub method: adw::ComboRow,
    pub manual: adw::PreferencesGroup,
    pub address: adw::EntryRow,
    pub netmask: adw::EntryRow,
    pub gateway: adw::EntryRow,
    pub auto_dns: adw::SwitchRow,
    pub dns: adw::EntryRow,
    pub ipv6: adw::ComboRow,
    pub mac: adw::ComboRow,
    pub apply: gtk4::Button,
}

macro_rules! ip {
    ($ui:expr) => {
        $crate::ip::Ip {
            method: $ui.ip_method.clone(),
            manual: $ui.ip_manual.clone(),
            address: $ui.ip_address.clone(),
            netmask: $ui.ip_netmask.clone(),
            gateway: $ui.ip_gateway.clone(),
            auto_dns: $ui.ip_auto_dns.clone(),
            dns: $ui.ip_dns.clone(),
            ipv6: $ui.ip_ipv6.clone(),
            mac: $ui.ip_mac.clone(),
            apply: $ui.ip_apply.clone(),
        }
    };
}
pub(crate) use ip;

pub fn valid_address(text: &str) -> bool {
    text.trim().parse::<Ipv4Addr>().is_ok()
}

pub fn valid_netmask(text: &str) -> bool {
    text.trim()
        .parse::<Ipv4Addr>()
        .is_ok_and(|mask| u32::from(mask).leading_ones() + u32::from(mask).trailing_zeros() == 32)
}

pub fn valid_servers(text: &str) -> bool {
    text.split(',')
        .map(str::trim)
        .filter(|server| !server.is_empty())
        .all(|server| server.parse::<std::net::IpAddr>().is_ok())
}

fn mark(row: &adw::EntryRow, valid: bool) -> bool {
    if valid || row.text().is_empty() {
        row.remove_css_class("error");
    } else {
        row.add_css_class("error");
    }
    valid
}

impl Ip {
    pub fn connect(self, applied: impl Fn() + 'static) {
        self.apply.connect_clicked(move |apply| {
            apply.set_sensitive(false);
            applied();
        });
        let (method, auto_dns) = (self.method.clone(), self.auto_dns.clone());
        let (ipv6, mac) = (self.ipv6.clone(), self.mac.clone());
        let entries = [
            self.address.clone(),
            self.netmask.clone(),
            self.gateway.clone(),
            self.dns.clone(),
        ];
        let check = Rc::new(move || {
            let manual = self.method.selected() == MANUAL;
            self.manual.set_visible(manual);
            let address = mark(&self.address, valid_address(&self.address.text()));
            let netmask = mark(&self.netmask, valid_netmask(&self.netmask.text()));
            let gateway = mark(&self.gateway, valid_address(&self.gateway.text()))
                || self.gateway.text().is_empty();
            let dns = mark(&self.dns, valid_servers(&self.dns.text()));
            self.apply
                .set_sensitive(dns && (!manual || address && netmask && gateway));
        });
        for combo in [method, ipv6, mac] {
            let check = Rc::clone(&check);
            combo.connect_selected_notify(move |_| check());
        }
        for entry in entries {
            let check = Rc::clone(&check);
            entry.connect_changed(move |_| check());
        }
        auto_dns.connect_active_notify(move |_| check());
    }
}

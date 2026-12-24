use std::cell::RefCell;
use std::net::{IpAddr, Ipv4Addr};
use std::rc::Rc;

use adw::prelude::*;
use gettextrs::gettext;
use glimpse_services::{Mac, Method, NetworkChange, NetworkOptions};

const IPV4: [Method; 3] = [Method::Automatic, Method::Manual, Method::Off];
const IPV6: [Method; 2] = [Method::Automatic, Method::Off];
const MACS: [Mac; 4] = [Mac::Default, Mac::Permanent, Mac::Random, Mac::Stable];
const HOME: u8 = 24;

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
    pub held: RefCell<NetworkOptions>,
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
            held: Default::default(),
        }
    };
}
pub(crate) use ip;

fn address(text: &str) -> Option<Ipv4Addr> {
    text.trim().parse().ok()
}

fn prefix(text: &str) -> Option<u8> {
    let mask = u32::from(address(text)?);
    let ones = mask.leading_ones();
    let whole = ones > 0 && ones + mask.trailing_zeros() == u32::BITS;
    whole.then_some(ones as u8)
}

fn netmask(prefix: u8) -> Ipv4Addr {
    let zeros = u32::BITS.saturating_sub(prefix.into());
    Ipv4Addr::from(u32::MAX.checked_shl(zeros).unwrap_or(0))
}

fn servers(text: &str) -> Option<Vec<IpAddr>> {
    let servers = text.split(',').map(str::trim);
    let servers = servers.filter(|server| !server.is_empty());
    servers.map(|server| server.parse().ok()).collect()
}

fn mark(row: &adw::EntryRow, valid: bool) -> bool {
    if valid || row.text().is_empty() {
        row.remove_css_class("error");
    } else {
        row.add_css_class("error");
    }
    valid
}

fn choose<T: PartialEq>(row: &adw::ComboRow, values: &[T], value: T) {
    let at = values.iter().position(|one| *one == value);
    let own = values.len() as u32;
    if let Some(names) = row.model().and_downcast::<gtk4::StringList>() {
        let custom = gettext("Custom");
        let custom = [custom.as_str()];
        let extra = if at.is_none() { &custom[..] } else { &[] };
        names.splice(own, names.n_items().saturating_sub(own), extra);
    }
    row.set_selected(at.map_or(own, |at| at as u32));
}

fn chosen<T: Copy>(row: &adw::ComboRow, values: &[T], held: T) -> T {
    let at = row.selected() as usize;
    values.get(at).copied().unwrap_or(held)
}

impl Ip {
    pub fn connect(self, applied: impl Fn(NetworkChange) + 'static) -> Rc<Self> {
        let form = Rc::new(self);
        for combo in [&form.method, &form.ipv6, &form.mac] {
            let form = Rc::clone(&form);
            combo.connect_selected_notify(move |_| form.check());
        }
        for entry in [&form.address, &form.netmask, &form.gateway, &form.dns] {
            let form = Rc::clone(&form);
            entry.connect_changed(move |_| form.check());
        }
        let checked = Rc::clone(&form);
        form.auto_dns
            .connect_active_notify(move |_| checked.check());
        let sent = Rc::clone(&form);
        form.apply.connect_clicked(move |apply| {
            apply.set_sensitive(false);
            let from = sent.held.borrow().clone();
            applied(NetworkChange::Addresses {
                from,
                to: sent.read(),
            });
        });
        form
    }

    pub fn show(&self, options: &NetworkOptions) {
        self.held.replace(options.clone());
        choose(&self.method, &IPV4, options.ipv4);
        choose(&self.ipv6, &IPV6, options.ipv6);
        choose(&self.mac, &MACS, options.mac);
        let text = |address: Option<Ipv4Addr>| address.map(|address| address.to_string());
        let (address, prefix) = options.address.unzip();
        self.address.set_text(&text(address).unwrap_or_default());
        self.netmask
            .set_text(&netmask(prefix.unwrap_or(HOME)).to_string());
        self.gateway
            .set_text(&text(options.gateway).unwrap_or_default());
        self.auto_dns.set_active(options.auto_dns);
        let servers: Vec<String> = options.dns.iter().map(IpAddr::to_string).collect();
        self.dns.set_text(&servers.join(", "));
        self.check();
    }

    fn read(&self) -> NetworkOptions {
        let held = self.held.borrow();
        let prefix = prefix(&self.netmask.text());
        NetworkOptions {
            ipv4: chosen(&self.method, &IPV4, held.ipv4),
            address: address(&self.address.text()).zip(prefix),
            gateway: address(&self.gateway.text()),
            auto_dns: self.auto_dns.is_active(),
            dns: servers(&self.dns.text()).unwrap_or_default(),
            ipv6: chosen(&self.ipv6, &IPV6, held.ipv6),
            mac: chosen(&self.mac, &MACS, held.mac),
            ..held.clone()
        }
    }

    pub fn check(&self) {
        let wanted = self.read();
        let held = self.held.borrow();
        let manual = wanted.ipv4 == Method::Manual;
        self.manual.set_visible(manual);
        let right = |row: &adw::EntryRow| address(&row.text()).is_some();
        let address = mark(&self.address, right(&self.address));
        let netmask = mark(&self.netmask, prefix(&self.netmask.text()).is_some());
        let gateway = mark(&self.gateway, right(&self.gateway)) || self.gateway.text().is_empty();
        let has_a_use = |server: &IpAddr| {
            let (method, before) = match server.is_ipv4() {
                true => (wanted.ipv4, held.ipv4),
                false => (wanted.ipv6, held.ipv6),
            };
            matches!(method, Method::Automatic | Method::Manual)
                || method == before && held.dns.contains(server)
        };
        let servers = servers(&self.dns.text());
        let dns = servers.is_some_and(|servers| servers.iter().all(has_a_use));
        let dns = mark(&self.dns, dns);
        let valid = dns && (!manual || address && netmask && gateway);
        self.apply.set_sensitive(valid && wanted != *held);
    }
}

#[cfg(test)]
#[path = "../tests/unit/ip.rs"]
mod tests;

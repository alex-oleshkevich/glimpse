use std::rc::Rc;

use adw::prelude::*;
use gettextrs::gettext;
use glimpse_compositors::contract::setting::*;
use glimpse_compositors::model::Setting;
use relm4::prelude::*;

use super::Output;
use crate::bind::Bindings;
use crate::ui::ui;

const DEVICES: &str = "/proc/bus/input/devices";

ui!(View: adw::ToolbarView = "mouse" {
    tabs: adw::PreferencesGroup,
    button: adw::ComboRow,
    mouse_speed: adw::ActionRow,
    mouse_speed_scale: gtk::Scale,
    acceleration: adw::SwitchRow,
    mouse_natural: adw::SwitchRow,
    scroll_speed: adw::ActionRow,
    scroll_speed_scale: gtk::Scale,
    touchpad: gtk::Box,
    touchpad_enabled: adw::SwitchRow,
    typing: adw::SwitchRow,
    external: adw::SwitchRow,
    touchpad_speed: adw::ActionRow,
    touchpad_speed_scale: gtk::Scale,
    touchpad_taps: adw::PreferencesGroup,
    tap: adw::SwitchRow,
    tap_drag: adw::SwitchRow,
    click: adw::ComboRow,
    scroll: adw::ComboRow,
    touchpad_natural: adw::SwitchRow,
    focus_follows: adw::SwitchRow,
    follows_focus: adw::SwitchRow,
    hide_after: adw::SpinRow,
    hide_typing: adw::SwitchRow,
});

pub struct Mouse;

#[relm4::component(pub)]
impl SimpleComponent for Mouse {
    type Init = Rc<Bindings>;
    type Input = ();
    type Output = Output;

    view! {
        #[root]
        #[template]
        View {}
    }

    fn init(
        bindings: Rc<Bindings>,
        root: Self::Root,
        _sender: ComponentSender<Self>,
    ) -> ComponentParts<Self> {
        let model = Mouse;
        let widgets = view_output!();
        bind(&bindings, &root);
        if bindings.live() {
            let touchpad = std::fs::read_to_string(DEVICES).is_ok_and(|list| has_touchpad(&list));
            root.tabs.set_visible(touchpad);
            root.touchpad.set_visible(touchpad);
        }
        ComponentParts { model, widgets }
    }
}

fn has_touchpad(devices: &str) -> bool {
    let bits = |device: &str, name: &str| {
        let line = device.lines().find_map(|line| {
            let line = line.strip_prefix("B: ")?.strip_prefix(name)?;
            line.strip_prefix('=')
        });
        let last = line.and_then(|line| line.split_whitespace().next_back());
        last.and_then(|word| u64::from_str_radix(word, 16).ok())
            .unwrap_or_default()
    };
    devices.split("\n\n").any(|device| {
        let (pointer, direct) = (1, 1 << 1);
        let multitouch = 1 << 0x2f;
        bits(device, "PROP") & (pointer | direct) == pointer
            && bits(device, "ABS") & multitouch != 0
    })
}

fn bind(bindings: &Rc<Bindings>, ui: &View) {
    for (row, name) in [
        (&ui.acceleration, MOUSE_ACCELERATION),
        (&ui.mouse_natural, MOUSE_NATURAL_SCROLL),
        (&ui.touchpad_enabled, TOUCHPAD_ENABLED),
        (&ui.typing, TOUCHPAD_OFF_WHILE_TYPING),
        (&ui.external, TOUCHPAD_OFF_WITH_MOUSE),
        (&ui.tap, TOUCHPAD_TAP),
        (&ui.tap_drag, TOUCHPAD_TAP_DRAG),
        (&ui.touchpad_natural, TOUCHPAD_NATURAL_SCROLL),
        (&ui.focus_follows, POINTER_FOCUS_FOLLOWS),
        (&ui.follows_focus, POINTER_FOLLOWS_FOCUS),
        (&ui.hide_typing, POINTER_HIDE_WHILE_TYPING),
    ] {
        bindings.setting_switch(row, name);
    }
    for (row, scale, name) in [
        (&ui.mouse_speed, &ui.mouse_speed_scale, MOUSE_SPEED),
        (&ui.scroll_speed, &ui.scroll_speed_scale, MOUSE_SCROLL_SPEED),
        (&ui.touchpad_speed, &ui.touchpad_speed_scale, TOUCHPAD_SPEED),
    ] {
        bindings.setting_number(row, &row.title(), &scale.adjustment(), name);
    }
    let hide = &ui.hide_after;
    bindings.setting_number(hide, &hide.title(), &hide.adjustment(), POINTER_HIDE_AFTER);

    bindings.setting_choice(
        &ui.button,
        MOUSE_LEFT_HANDED,
        [false, true].map(Setting::Flag).into(),
    );
    let texts = |texts: &[&str]| texts.iter().map(|it| Setting::Text((*it).into())).collect();
    let clicks = texts(&["", "fingers", "areas"]);
    bindings.setting_choice(&ui.click, TOUCHPAD_CLICK, clicks);
    let scrolls = texts(&["", "two-finger", "edge", "off"]);
    bindings.setting_choice(&ui.scroll, TOUCHPAD_SCROLL, scrolls);

    let ui = ui.clone();
    bindings.follow_compositor(move |compositor| {
        let on = compositor.value(TOUCHPAD_ENABLED) != Some(Setting::Flag(false));
        ui.touchpad_taps.set_sensitive(on);
        for (row, name) in [
            (&ui.focus_follows, POINTER_FOCUS_FOLLOWS),
            (&ui.follows_focus, POINTER_FOLLOWS_FOCUS),
        ] {
            row.set_subtitle(&match compositor.fixed(name) {
                true => gettext("Turned on in config.kdl"),
                false => String::new(),
            });
        }
    });
}

#[cfg(test)]
#[path = "../../tests/unit/pages/mouse.rs"]
mod tests;

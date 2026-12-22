use std::cell::Cell;
use std::rc::Rc;

use adw::prelude::*;
use gettextrs::gettext;
use relm4::prelude::*;

use super::Output;
use crate::item::{Event, Item, List, NORMAL, Port, speaker};
use crate::ui::ui;

const BOOSTED: f64 = 150.0;

ui!(View: adw::ToolbarView = "sound" {
    output: adw::ComboRow,
    volume: gtk::Scale,
    mute: gtk::ToggleButton,
    test: adw::ActionRow,
    input: adw::ComboRow,
    gain: gtk::Scale,
    input_mute: gtk::ToggleButton,
    level: gtk::LevelBar,
    apps_count: gtk::Label,
    boost: adw::SwitchRow,
    apps: adw::PreferencesGroup,
});

ui!(TestDialog: adw::Dialog = "sound_test" { left: gtk::Button, right: gtk::Button });

pub struct Sound {
    view: View,
    outputs: Vec<Port>,
    inputs: Vec<Port>,
    output: usize,
    input: usize,
    apps: Vec<(&'static str, Port)>,
    list: List,
    quiet: Rc<Cell<bool>>,
}

#[derive(Debug)]
pub enum Input {
    Output(u32),
    Source(u32),
    Volume(f64),
    Gain(f64),
    Mute(bool),
    MuteSource(bool),
    Boost(bool),
    App(Event),
    Test,
}

#[relm4::component(pub)]
impl SimpleComponent for Sound {
    type Init = ();
    type Input = Input;
    type Output = Output;

    view! {
        #[root]
        #[template]
        View {
            #[template_child]
            output {
                set_model: Some(&super::choices(&["Speakers", "Headphones", "Desk Display"])),
                connect_selected_notify[sender] => move |row| {
                    sender.input(Input::Output(row.selected()));
                },
            },
            #[template_child]
            input {
                set_model: Some(&super::choices(&["Internal Microphone", "Headset"])),
                connect_selected_notify[sender] => move |row| {
                    sender.input(Input::Source(row.selected()));
                },
            },
            #[template_child]
            mute {
                #[watch]
                set_active: model.outputs[model.output].muted,
                #[watch]
                set_icon_name: speaker(model.outputs[model.output]),
                connect_toggled[sender] => move |button| {
                    sender.input(Input::Mute(button.is_active()));
                },
            },
            #[template_child]
            input_mute {
                #[watch]
                set_active: model.inputs[model.input].muted,
                #[watch]
                set_icon_name: match model.inputs[model.input].muted {
                    true => "microphone-sensitivity-muted-symbolic",
                    false => "audio-input-microphone-symbolic",
                },
                connect_toggled[sender] => move |button| {
                    sender.input(Input::MuteSource(button.is_active()));
                },
            },
            #[template_child]
            level {
                #[watch]
                set_value: match model.inputs[model.input] {
                    Port { muted: true, .. } => 0.0,
                    Port { volume, .. } => volume / NORMAL * 0.7,
                },
            },
            #[template_child]
            boost {
                connect_active_notify[sender] => move |row| {
                    sender.input(Input::Boost(row.is_active()));
                },
            },
            #[template_child]
            test {
                connect_activated => Input::Test,
            },
            #[template_child]
            apps_count {
                set_label: &model.apps.len().to_string(),
            },
        }
    }

    fn init(_: (), root: Self::Root, sender: ComponentSender<Self>) -> ComponentParts<Self> {
        let port = |volume| Port {
            volume,
            muted: false,
        };
        let mut model = Sound {
            view: root.clone(),
            outputs: vec![port(62.0), port(35.0), port(50.0)],
            inputs: vec![port(48.0), port(70.0)],
            output: 0,
            input: 0,
            apps: vec![
                ("Firefox", port(80.0)),
                (
                    "Spotify",
                    Port {
                        muted: true,
                        ..port(55.0)
                    },
                ),
            ],
            list: List::new(&root.apps, sender.input_sender(), Input::App),
            quiet: Rc::new(Cell::new(false)),
        };
        let widgets = view_output!();
        for (scale, message) in [
            (&root.volume, Input::Volume as fn(f64) -> Input),
            (&root.gain, Input::Gain),
        ] {
            let (quiet, input) = (Rc::clone(&model.quiet), sender.input_sender().clone());
            scale.connect_value_changed(move |scale| {
                if !quiet.get() {
                    let _ = input.send(message(scale.value()));
                }
            });
        }
        model.render();
        ComponentParts { model, widgets }
    }

    fn update(&mut self, message: Input, sender: ComponentSender<Self>) {
        match message {
            Input::Output(at) => {
                self.output = (at as usize).min(self.outputs.len() - 1);
                self.fill();
            }
            Input::Source(at) => {
                self.input = (at as usize).min(self.inputs.len() - 1);
                self.fill();
            }
            Input::Volume(volume) => {
                self.outputs[self.output] = Port {
                    volume,
                    muted: false,
                };
            }
            Input::Gain(volume) => {
                self.inputs[self.input] = Port {
                    volume,
                    muted: false,
                };
            }
            Input::Mute(muted) => self.outputs[self.output].muted = muted,
            Input::MuteSource(muted) => self.inputs[self.input].muted = muted,
            Input::Boost(on) => {
                let upper = if on { BOOSTED } else { NORMAL };
                self.view.volume.adjustment().set_upper(upper);
                if !on {
                    for port in &mut self.outputs {
                        port.volume = port.volume.min(NORMAL);
                    }
                }
            }
            Input::App(Event::Volume(at, volume)) => {
                self.apps[at].1 = Port {
                    volume,
                    muted: false,
                };
            }
            Input::App(Event::Mute(at, muted)) => self.apps[at].1.muted = muted,
            Input::App(_) => {}
            Input::Test => self.test(&sender),
        }
        self.render();
    }
}

impl Sound {
    fn render(&mut self) {
        let items = self
            .apps
            .iter()
            .map(|(name, port)| Item {
                port: Some(*port),
                ..Item::new(*name)
            })
            .collect();
        self.list.show(items);
    }

    fn fill(&self) {
        self.quiet.set(true);
        self.view.volume.set_value(self.outputs[self.output].volume);
        self.view.gain.set_value(self.inputs[self.input].volume);
        self.quiet.set(false);
    }

    fn test(&self, sender: &ComponentSender<Self>) {
        let ui = <TestDialog as relm4::WidgetTemplate>::init(());
        for (button, title) in [
            (&ui.left, gettext("Playing on the left speaker")),
            (&ui.right, gettext("Playing on the right speaker")),
        ] {
            let output = sender.output_sender().clone();
            button.connect_clicked(move |_| {
                let _ = output.send(Output::Toast(title.clone()));
            });
        }
        ui.present(Some(&*self.view));
    }
}

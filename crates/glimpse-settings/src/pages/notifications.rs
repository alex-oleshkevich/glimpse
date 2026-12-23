use std::rc::Rc;

use adw::prelude::*;
use gettextrs::gettext;
use glimpse_dbus::notifications::{
    NotificationUrgency, NotificationsProvider, NotificationsProviderHandle,
};
use relm4::prelude::*;

use super::{Output, attempt};
use crate::bind::{Bindings, name};
use crate::store::Key;
use crate::ui::ui;

ui!(View: adw::ToolbarView = "notifications" {
    dnd: adw::SwitchRow,
    popups: adw::SwitchRow,
    popup_top_left: gtk::ToggleButton,
    popup_top_center: gtk::ToggleButton,
    popup_top_right: gtk::ToggleButton,
    popup_bottom_left: gtk::ToggleButton,
    popup_bottom_center: gtk::ToggleButton,
    popup_bottom_right: gtk::ToggleButton,
    hide: adw::SpinRow,
    most: adw::SpinRow,
    test: adw::ActionRow,
    keep: adw::SpinRow,
    clear: adw::ActionRow,
    osd: adw::SwitchRow,
    osd_top_left: gtk::ToggleButton,
    osd_top_center: gtk::ToggleButton,
    osd_top_right: gtk::ToggleButton,
    osd_bottom_left: gtk::ToggleButton,
    osd_bottom_center: gtk::ToggleButton,
    osd_bottom_right: gtk::ToggleButton,
    osd_hide: adw::SpinRow,
});

const EDGE: Key = &["notifications", "edge"];
const OSD_EDGE: Key = &["osd", "edge"];

pub struct Notifications {
    provider: Option<NotificationsProvider>,
    row: adw::SwitchRow,
    toggled: gtk::glib::SignalHandlerId,
    dnd: bool,
    serving: bool,
}

pub enum Input {
    Provider(NotificationsProvider),
    State(bool, bool),
    DoNotDisturb(bool),
    Test,
    Clear,
}

impl std::fmt::Debug for Input {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Input")
    }
}

async fn follow(input: relm4::Sender<Input>) -> anyhow::Result<()> {
    let connection = zbus::Connection::session().await?;
    let provider = NotificationsProvider::start(connection);
    let mut states = provider.handle().subscribe();
    if input.send(Input::Provider(provider)).is_err() {
        return Ok(());
    }
    loop {
        let (serving, dnd) = match &states.borrow_and_update().view {
            Some(view) => (view.serving, view.do_not_disturb.enabled),
            None => (false, false),
        };
        if input.send(Input::State(serving, dnd)).is_err() || states.changed().await.is_err() {
            return Ok(());
        }
    }
}

#[relm4::component(pub)]
impl SimpleComponent for Notifications {
    type Init = Rc<Bindings>;
    type Input = Input;
    type Output = Output;

    view! {
        #[root]
        #[template]
        View {
            #[template_child]
            dnd {
                #[watch]
                set_sensitive: model.serving,
            },
            #[template_child]
            test {
                #[watch]
                set_sensitive: model.serving,
                connect_activated => Input::Test,
            },
            #[template_child]
            clear {
                #[watch]
                set_sensitive: model.serving,
                connect_activated => Input::Clear,
            },
        }
    }

    fn init(
        bindings: Rc<Bindings>,
        root: Self::Root,
        sender: ComponentSender<Self>,
    ) -> ComponentParts<Self> {
        let input = sender.input_sender().clone();
        let toggled = root.dnd.connect_active_notify(move |row| {
            let _ = input.send(Input::DoNotDisturb(row.is_active()));
        });
        let model = Notifications {
            provider: None,
            row: root.dnd.clone(),
            toggled,
            dnd: false,
            serving: !bindings.live(),
        };
        let widgets = view_output!();

        bindings.switch(&root.popups, &["notifications", "enabled"], |config| {
            config.notifications.enabled
        });
        bindings.buttons(
            &gettext("Position"),
            EDGE,
            &[
                (&root.popup_top_left, "top-left"),
                (&root.popup_top_center, "top-center"),
                (&root.popup_top_right, "top-right"),
                (&root.popup_bottom_left, "bottom-left"),
                (&root.popup_bottom_center, "bottom-center"),
                (&root.popup_bottom_right, "bottom-right"),
            ],
            |config| name(&config.notifications.edge),
        );
        bindings.whole(&root.hide, &["notifications", "hide-delay"], |config| {
            config.notifications.hide_delay
        });
        bindings.whole(&root.most, &["notifications", "max-items"], |config| {
            config.notifications.max_items.into()
        });
        bindings.whole(&root.keep, &["notifications", "keep"], |config| {
            config.notifications.keep.into()
        });
        bindings.switch(&root.osd, &["osd", "enabled"], |config| config.osd.enabled);
        bindings.buttons(
            &gettext("On-Screen Display Position"),
            OSD_EDGE,
            &[
                (&root.osd_top_left, "top-left"),
                (&root.osd_top_center, "top-center"),
                (&root.osd_top_right, "top-right"),
                (&root.osd_bottom_left, "bottom-left"),
                (&root.osd_bottom_center, "bottom-center"),
                (&root.osd_bottom_right, "bottom-right"),
            ],
            |config| name(&config.osd.edge),
        );
        bindings.whole(&root.osd_hide, &["osd", "duration"], |config| {
            config.osd.duration
        });

        if bindings.live() {
            let input = sender.input_sender().clone();
            relm4::spawn(async move {
                if let Err(error) = follow(input).await {
                    tracing::warn!("cannot follow notifications: {error:#}");
                }
            });
        }
        ComponentParts { model, widgets }
    }

    fn update(&mut self, message: Input, sender: ComponentSender<Self>) {
        match message {
            Input::Provider(provider) => self.provider = Some(provider),
            Input::State(serving, dnd) => {
                (self.serving, self.dnd) = (serving, dnd);
                self.row.block_signal(&self.toggled);
                self.row.set_active(dnd);
                self.row.unblock_signal(&self.toggled);
            }
            Input::DoNotDisturb(on) if on != self.dnd => {
                self.dnd = on;
                let failed = gettext("Do Not Disturb could not be changed");
                self.call(&sender, None, failed, move |provider| async move {
                    Ok(provider.set_do_not_disturb(on, 0).await?)
                });
            }
            Input::DoNotDisturb(_) => {}
            Input::Test => {
                let failed = gettext("The notification could not be sent");
                let (title, body) = (
                    gettext("Test Notification"),
                    gettext("This is how a notification reads"),
                );
                self.call(&sender, None, failed, move |provider| async move {
                    provider
                        .post(
                            "Glimpse",
                            crate::APP_ID,
                            "preferences-system-notifications-symbolic",
                            &title,
                            &body,
                            NotificationUrgency::Normal,
                        )
                        .await?;
                    Ok(())
                });
            }
            Input::Clear => {
                let failed = gettext("The history could not be cleared");
                let done = Some(gettext("History cleared"));
                self.call(&sender, done, failed, move |provider| async move {
                    Ok(provider.clear_all().await?)
                });
            }
        }
    }
}

impl Notifications {
    fn call<F>(
        &self,
        sender: &ComponentSender<Self>,
        done: Option<String>,
        failed: String,
        work: impl FnOnce(NotificationsProviderHandle) -> F + Send + 'static,
    ) where
        F: Future<Output = anyhow::Result<()>> + Send + 'static,
    {
        if let Some(provider) = &self.provider {
            let handle = provider.handle();
            let input = sender.input_sender().clone();
            attempt(sender.output_sender(), done, failed, async move {
                let answer = work(handle.clone()).await;
                if answer.is_err()
                    && let Some(view) = handle.snapshot().view
                {
                    let _ = input.send(Input::State(view.serving, view.do_not_disturb.enabled));
                }
                answer
            });
        }
    }
}

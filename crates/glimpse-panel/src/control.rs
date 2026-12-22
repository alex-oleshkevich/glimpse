use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gio::prelude::*;
use glib::Variant;
use glimpse_dbus::panel::{INTERFACE, PATH};

const XML: &str = include_str!("../../../data/dbus-1/interfaces/me.aresa.Glimpse.Shell.Panel1.xml");

pub(crate) struct Control {
    connection: gio::DBusConnection,
    registration: Option<gio::RegistrationId>,
    owner: Option<gio::OwnerId>,
    actions: gio::SimpleActionGroup,
    handlers: Vec<glib::SignalHandlerId>,
    pending: Rc<Pending>,
}

impl Drop for Control {
    fn drop(&mut self) {
        for handler in self.handlers.drain(..) {
            self.actions.disconnect(handler);
        }
        if let Some(source) = self.pending.source.take() {
            source.remove();
        }
        if let Some(owner) = self.owner.take() {
            gio::bus_unown_name(owner);
        }
        if let Some(registration) = self.registration.take() {
            let _ = self.connection.unregister_object(registration);
        }
    }
}

#[derive(Default)]
struct Pending {
    properties: RefCell<Vec<&'static str>>,
    source: Cell<Option<glib::SourceId>>,
}

impl Pending {
    fn queue(self: &Rc<Self>, connection: &gio::DBusConnection, name: &str) {
        let property = match name {
            "visibility" => "Bars",
            name if name.starts_with("applet.") => "Applets",
            _ => return,
        };
        let mut properties = self.properties.borrow_mut();
        if properties.contains(&property) {
            return;
        }
        properties.push(property);
        if properties.len() > 1 {
            return;
        }
        let pending = self.clone();
        let connection = connection.clone();
        self.source.set(Some(glib::idle_add_local_once(move || {
            pending.source.take();
            let changed = glib::VariantDict::new(None).end();
            let signal = Variant::tuple_from_iter([
                INTERFACE.to_variant(),
                changed,
                pending.properties.take().to_variant(),
            ]);
            if let Err(error) = connection.emit_signal(
                None,
                PATH,
                "org.freedesktop.DBus.Properties",
                "PropertiesChanged",
                Some(&signal),
            ) {
                tracing::warn!(%error, "cannot publish panel changes");
            }
        })));
    }
}

pub(crate) fn install(
    app: &gio::Application,
    actions: &gio::SimpleActionGroup,
) -> Result<Control, glib::Error> {
    let connection = app.dbus_connection().ok_or_else(|| {
        glib::Error::new(
            gio::IOErrorEnum::NotConnected,
            "missing GTK session connection",
        )
    })?;
    let id = app.application_id().ok_or_else(|| {
        glib::Error::new(
            gio::IOErrorEnum::InvalidArgument,
            "missing GTK application id",
        )
    })?;
    let name = glimpse_dbus::panel_bus_name(&id);
    if !gio::dbus_is_name(&name) {
        return Err(glib::Error::new(
            gio::IOErrorEnum::InvalidArgument,
            "invalid panel bus name",
        ));
    }
    let interface = gio::DBusNodeInfo::for_xml(XML)?
        .lookup_interface(INTERFACE)
        .ok_or_else(|| {
            glib::Error::new(gio::IOErrorEnum::InvalidData, "missing Panel1 interface")
        })?;
    let commands = actions.clone();
    let state = actions.clone();
    let registration = connection
        .register_object(PATH, &interface)
        .method_call(move |_, _, _, _, method, args, call| {
            match dispatch(&commands, method, &args) {
                Ok(()) => call.return_value(None),
                Err(error) => call.return_error(error, "invalid panel command"),
            }
        })
        .property(move |_, _, _, _, property| {
            if property == "Bars" {
                return state.action_state("visibility").unwrap_or_else(|| {
                    Variant::array_from_iter_with_type(
                        glib::VariantTy::VARDICT,
                        std::iter::empty::<Variant>(),
                    )
                });
            }
            let mut names = state.list_actions();
            names.sort_unstable();
            Variant::array_from_iter_with_type(
                glib::VariantTy::VARDICT,
                names
                    .iter()
                    .filter(|name| name.starts_with("applet."))
                    .filter_map(|name| state.action_state(name)),
            )
        })
        .build()?;
    let pending = Rc::new(Pending::default());
    let changed = {
        let pending = pending.clone();
        let connection = connection.clone();
        move |_: &gio::SimpleActionGroup, name: &str| pending.queue(&connection, name)
    };
    let handlers = vec![
        actions.connect_action_added(None, changed.clone()),
        actions.connect_action_removed(None, changed.clone()),
        actions.connect_action_state_changed(None, move |group, name, _| changed(group, name)),
    ];
    let owner = gio::bus_own_name_on_connection(
        &connection,
        &name,
        gio::BusNameOwnerFlags::DO_NOT_QUEUE,
        |_, _| {},
        |_, name| tracing::warn!(name, "cannot own the panel name"),
    );
    Ok(Control {
        connection,
        registration: Some(registration),
        owner: Some(owner),
        actions: actions.clone(),
        handlers,
        pending,
    })
}

fn dispatch(
    actions: &gio::SimpleActionGroup,
    method: &str,
    args: &Variant,
) -> Result<(), gio::DBusError> {
    use gio::DBusError::{InvalidArgs, UnknownObject};

    match method {
        "SetVisibility" => {
            let (verb, output, edge, _) = args
                .get::<(String, String, String, u32)>()
                .ok_or(InvalidArgs)?;
            if crate::app::Verb::parse(&verb).is_none()
                || output.len() > 255
                || !matches!(edge.as_str(), "" | "top" | "bottom" | "left" | "right")
            {
                return Err(InvalidArgs);
            }
            let bars = actions.action_state("visibility").ok_or(UnknownObject)?;
            if !bars.iter().any(|bar| {
                let row = glib::VariantDict::new(Some(&bar));
                let matches = |key: &str, value: &str| {
                    value.is_empty()
                        || row.lookup_value(key, None).as_ref().and_then(Variant::str)
                            == Some(value)
                };
                matches("Connector", &output) && matches("Edge", &edge)
            }) {
                return Err(UnknownObject);
            }
            actions.activate_action("visibility", Some(args));
        }
        "ClosePopovers" => actions.activate_action("close-popovers", None),
        _ => {
            let id = args.child_value(0);
            let id = id.str().ok_or(InvalidArgs)?;
            if id.len() > "applet.".len() + 20 || !id.starts_with("applet.") {
                return Err(UnknownObject);
            }
            let state = actions.action_state(id).ok_or(UnknownObject)?;
            if matches!(method, "Click" | "Scroll")
                && glib::VariantDict::new(Some(&state)).lookup::<bool>("OwnView") != Ok(Some(false))
            {
                return Err(InvalidArgs);
            }
            let argument = match method {
                "Click" => args.child_value(1),
                "Scroll" => {
                    let dx = args.child_get::<f64>(1);
                    let dy = args.child_get::<f64>(2);
                    if !dx.is_finite() || !dy.is_finite() {
                        return Err(InvalidArgs);
                    }
                    (dx, dy).to_variant()
                }
                "Open" | "Close" | "Toggle" => ().to_variant(),
                _ => return Err(InvalidArgs),
            };
            actions.activate_action(
                id,
                Some(&(method.to_ascii_lowercase(), argument).to_variant()),
            );
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "../tests/unit/control.rs"]
pub(crate) mod tests;

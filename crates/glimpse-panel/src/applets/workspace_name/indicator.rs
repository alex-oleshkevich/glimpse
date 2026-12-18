use std::cell::RefCell;
use std::rc::Rc;

use gettextrs::gettext;
use glimpse_config::{Applet as AppletConfig, AppletKind};
use glimpse_dbus::notifications::NotificationsProviderHandle;
use glimpse_services::{Capability, CompositorHandle, WorkspaceInfo, WorkspaceRef};
use glimpse_widgets::{IndicatorSpec, WorkspaceNamePopover};
use gtk4::glib;
use gtk4::prelude::Cast as _;

use crate::applet::popover::Seat;
use crate::applet::{
    Applet, Button, Ctx, Direction, Input, Opener, Pointer, Report, report_failure, spawn_command,
    wording,
};

use super::render;

type Pending = Rc<RefCell<Option<(u64, Option<String>)>>>;

pub struct WorkspaceName {
    compositor: CompositorHandle,
    notifications: NotificationsProviderHandle,
    output: Option<String>,
    workspaces: Vec<WorkspaceInfo>,
    recent: Vec<String>,
    current: Rc<RefCell<Option<WorkspaceInfo>>>,
    pending: Pending,
    tooltip_format: Option<String>,
    spec: Vec<IndicatorSpec>,
    shown: glib::WeakRef<WorkspaceNamePopover>,
}

impl Applet for WorkspaceName {
    fn configure(&mut self, ctx: &Ctx, config: &AppletConfig) {
        let AppletKind::WorkspaceName { .. } = &config.kind else {
            return;
        };
        self.output = ctx.output().map(str::to_owned);
        self.tooltip_format = config.kind.tooltip_format().map(str::to_owned);

        self.refresh();
    }

    fn handle(&mut self, ctx: &Ctx, input: &Input) {
        match input {
            Input::Woken => {}
            Input::Pointer(Pointer::Press(Button::Middle)) => {
                let named = self
                    .current
                    .borrow()
                    .as_ref()
                    .filter(|workspace| {
                        workspace.name.is_some()
                            && self.compositor.supports(Capability::RenameWorkspace)
                    })
                    .map(|workspace| workspace.id);
                if let Some(id) = named {
                    rename(
                        &self.compositor,
                        &self.notifications,
                        &ctx.opener(),
                        &self.pending,
                        id,
                        None,
                    );
                }
                return;
            }
            Input::Pointer(Pointer::Scroll(direction)) => {
                step(&self.compositor, *direction);
                return;
            }
            Input::Tick | Input::Pointer(_) => return,
        }
        self.workspaces = snapshot(&self.compositor);
        render::remember(&mut self.recent, &self.workspaces);
        self.refresh();
    }

    fn indicators(&self) -> Vec<IndicatorSpec> {
        self.spec.clone()
    }

    fn popover(&mut self, seat: &Seat) -> Option<gtk4::Widget> {
        if !self.compositor.supports(Capability::RenameWorkspace) {
            return None;
        }
        let shown = WorkspaceNamePopover::new();
        let opener = seat.opener();
        opener.typing(true);

        shown.connect_submitted({
            let opener = opener.clone();
            let current = self.current.clone();
            let pending = self.pending.clone();
            let compositor = self.compositor.clone();
            let notifications = self.notifications.clone();
            move |_, typed| {
                opener.close_popover();
                let Some(workspace) = current.borrow().clone() else {
                    return;
                };
                if let Some(name) = render::rename(workspace.name.as_deref(), &typed) {
                    rename(
                        &compositor,
                        &notifications,
                        &opener,
                        &pending,
                        workspace.id,
                        name,
                    );
                }
            }
        });

        shown.connect_cancelled({
            let opener = opener.clone();
            move |_| opener.close_popover()
        });

        self.shown.set(Some(&shown));
        self.refresh();
        Some(shown.upcast())
    }
}

impl WorkspaceName {
    pub fn start(compositor: CompositorHandle, notifications: NotificationsProviderHandle) -> Self {
        let workspaces = snapshot(&compositor);
        let mut recent = Vec::new();
        render::remember(&mut recent, &workspaces);
        Self {
            workspaces,
            recent,
            compositor,
            notifications,
            output: None,
            current: Rc::default(),
            pending: Rc::default(),
            tooltip_format: None,
            spec: Vec::new(),
            shown: glib::WeakRef::new(),
        }
    }

    fn refresh(&mut self) {
        let mut current = render::current(&self.workspaces, self.output.as_deref()).cloned();
        if let (Some(workspace), Some((id, name))) = (current.as_mut(), &*self.pending.borrow())
            && workspace.id == *id
        {
            workspace.name = name.clone();
        }
        self.spec = current
            .iter()
            .map(|workspace| IndicatorSpec {
                label: Some(render::chip(workspace)),
                tooltip: Some(render::tooltip(workspace, self.tooltip_format.as_deref())),
                ..Default::default()
            })
            .collect();
        self.current.replace(current);
        if let Some(shown) = self.shown.upgrade() {
            self.dress(&shown);
        }
    }

    fn dress(&self, shown: &WorkspaceNamePopover) {
        let current = self.current.borrow();
        let Some(workspace) = current.as_ref() else {
            shown.set_workspace("");
            shown.set_name("");
            return;
        };
        shown.set_workspace(&render::title(workspace));
        shown.set_name(workspace.name.as_deref().unwrap_or_default());
        shown.set_taken(&render::taken(&self.workspaces, workspace.id));
        shown.set_recent(&render::suggestions(&self.recent, &self.workspaces));
    }
}

fn step(compositor: &CompositorHandle, direction: Direction) {
    let compositor = compositor.clone();
    let target = target(direction);
    spawn_command("compositor.focus_workspace", async move {
        compositor.focus_workspace(target).await
    });
}

fn target(direction: Direction) -> WorkspaceRef {
    match direction {
        Direction::Down | Direction::Right => WorkspaceRef::Next,
        Direction::Up | Direction::Left => WorkspaceRef::Prev,
    }
}

fn snapshot(compositor: &CompositorHandle) -> Vec<WorkspaceInfo> {
    compositor
        .snapshot()
        .workspaces
        .map(|value| value.workspaces)
        .unwrap_or_default()
}

fn rename(
    compositor: &CompositorHandle,
    notifications: &NotificationsProviderHandle,
    opener: &Opener,
    pending: &Pending,
    id: u64,
    name: Option<String>,
) {
    let asked = (id, name.clone());
    pending.replace(Some(asked.clone()));
    opener.wake();

    let report = Report {
        notifications: notifications.clone(),
        app_name: gettext("Workspaces"),
        icon: render::ICON.to_owned(),
        summary: gettext("Could not rename the workspace"),
    };
    let unavailable = gettext("The compositor is unavailable.");
    let compositor = compositor.clone();
    let opener = opener.clone();
    let pending = pending.clone();
    relm4::spawn_local(async move {
        let outcome = compositor.rename_workspace(id, name).await;
        if pending.borrow().as_ref() == Some(&asked) {
            pending.replace(None);
            opener.wake();
        }
        let Err(error) = outcome else {
            return;
        };
        report_failure(
            "compositor.rename_workspace",
            report,
            wording(&error, &unavailable),
            error,
        )
        .await;
    });
}

#[cfg(test)]
#[path = "../../../tests/unit/applets/workspace_name/indicator.rs"]
pub(crate) mod tests;

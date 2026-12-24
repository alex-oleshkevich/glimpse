pub mod actions_menu;
pub mod answer_row;
pub mod grid_cell;
pub mod grid_page;
pub mod list_page;

pub use actions_menu::ActionsMenu;
pub use answer_row::AnswerRow;
pub use grid_cell::GridCell;
pub use grid_page::GridPage;
pub use list_page::ListPage;

use gettextrs::gettext;
use glimpse_widgets::Placeholder;

use crate::host::Empty;

type Callback<T> = std::cell::OnceCell<Box<dyn Fn(T)>>;

pub(crate) fn part<T: gtk4::prelude::IsA<gtk4::glib::Object>>(
    builder: &gtk4::Builder,
    id: &str,
) -> T {
    builder
        .object(id)
        .unwrap_or_else(|| panic!("a launcher resource has no {id}"))
}

pub(crate) fn built(name: &str) -> gtk4::Builder {
    gtk4::Builder::from_resource(&format!("/me/aresa/GlimpseShell/launcher/{name}.ui"))
}

fn show_empty(stack: &gtk4::Stack, placeholder: &Placeholder, empty: Empty) {
    let (title, description) = match empty {
        Empty::None => return stack.set_visible_child_name("results"),
        Empty::Placeholder => (gettext("Nothing here yet"), None),
        Empty::NoResults => (
            gettext("No results"),
            Some(gettext("Press Esc to clear the search.")),
        ),
    };
    placeholder.set_title(Some(title.as_str()));
    placeholder.set_description(description.as_deref());
    stack.set_visible_child_name("empty");
}

#[cfg(test)]
#[path = "../../tests/unit/ui.rs"]
pub(crate) mod tests;

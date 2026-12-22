# glimpse-settings

The settings app. Every page runs on sample data held in its own model; nothing reads or changes the system.

- **A page is one blueprint and one relm4 component.** `ui!` loads the blueprint as a relm4 widget
  template, so the file is a plain object that `just preview` can open.
- **The order of `Page` is the order of the sidebar** in `window.blp`; the index of one selects the other.
- **Whatever a row leads to is a dialog**, never a page that slides in. Rows open one with the
  `dialog.open` action and its blueprint id. A dialog about one chosen item (a network, an applet)
  has the `item` class, which keeps it out of search and Reset.
- **Reset covers what a page owns.** A widget with the `no-reset` class only shows the current
  display, panel or tab. A page that owns lists implements `Kept`, which resets them as data.
- **A choice of one is hidden.** `pick_from` fills a device picker and shows it only with two or more.
- **A row that belongs to a list is an `Item`** shown through `List`. Fixed rows stay in the blueprint.
- **A value the user drags is never bound with `#[watch]`.** It is set from code while `quiet` is on,
  or the widget and the model chase each other.
- **Tests that build the window never touch a session bus.**

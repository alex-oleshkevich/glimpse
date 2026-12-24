use gtk4::gdk::{Key, ModifierType};

use super::{Command, map};
use crate::host::{PageKind, Step};

const NONE: ModifierType = ModifierType::empty();
const GRID: PageKind = PageKind::Grid { columns: 8 };

#[test]
fn left_and_right_move_cells_only_in_an_empty_grid() {
    assert_eq!(
        map(Key::Left, NONE, true, GRID, false),
        Some(Command::Step(Step::Left))
    );
    assert_eq!(map(Key::Right, NONE, false, GRID, false), None);
    assert_eq!(map(Key::Right, NONE, true, PageKind::List, false), None);
}

#[test]
fn control_up_and_down_step_between_groups() {
    let control = ModifierType::CONTROL_MASK;
    assert_eq!(
        map(Key::Up, control, false, PageKind::List, false),
        Some(Command::Step(Step::PreviousGroup))
    );
    assert_eq!(
        map(Key::Down, control, false, PageKind::List, false),
        Some(Command::Step(Step::NextGroup))
    );
}

#[test]
fn space_and_letters_type() {
    assert_eq!(map(Key::space, NONE, true, PageKind::List, false), None);
    assert_eq!(map(Key::a, NONE, true, PageKind::List, false), None);
}

#[test]
fn nothing_fires_while_an_input_method_composes() {
    assert_eq!(map(Key::Return, NONE, false, PageKind::List, true), None);
    assert_eq!(map(Key::Escape, NONE, false, PageKind::List, true), None);
}

#[test]
fn modified_keys_map_to_their_commands() {
    let list = PageKind::List;
    assert_eq!(
        map(Key::Return, ModifierType::SHIFT_MASK, false, list, false),
        Some(Command::Secondary)
    );
    assert_eq!(
        map(Key::k, ModifierType::CONTROL_MASK, false, list, false),
        Some(Command::Actions)
    );
    assert_eq!(
        map(Key::_9, ModifierType::ALT_MASK, false, list, false),
        Some(Command::Nth(9))
    );
    assert_eq!(
        map(Key::_0, ModifierType::ALT_MASK, false, list, false),
        None
    );
    assert_eq!(
        map(Key::BackSpace, NONE, true, list, false),
        Some(Command::BackspaceEmpty)
    );
    assert_eq!(map(Key::BackSpace, NONE, false, list, false), None);
}

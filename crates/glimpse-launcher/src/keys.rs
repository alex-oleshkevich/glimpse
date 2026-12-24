use gtk4::gdk::{Key, ModifierType};

use crate::host::{PageKind, Step};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Step(Step),
    Primary,
    Secondary,
    Actions,
    Nth(u8),
    Open,
    Escape,
    BackspaceEmpty,
}

pub fn map(
    key: Key,
    modifiers: ModifierType,
    query_empty: bool,
    page: PageKind,
    composing: bool,
) -> Option<Command> {
    if composing {
        return None;
    }
    let control = modifiers.contains(ModifierType::CONTROL_MASK);
    let shift = modifiers.contains(ModifierType::SHIFT_MASK);
    let alt = modifiers.contains(ModifierType::ALT_MASK);
    let grid = matches!(page, PageKind::Grid { .. });
    match key {
        Key::Escape => Some(Command::Escape),
        Key::Up | Key::KP_Up if control => Some(Command::Step(Step::PreviousGroup)),
        Key::Down | Key::KP_Down if control => Some(Command::Step(Step::NextGroup)),
        Key::Up | Key::KP_Up => Some(Command::Step(Step::Up)),
        Key::Down | Key::KP_Down => Some(Command::Step(Step::Down)),
        Key::p | Key::P if control => Some(Command::Step(Step::Up)),
        Key::n | Key::N if control => Some(Command::Step(Step::Down)),
        Key::Left | Key::KP_Left if grid && query_empty => Some(Command::Step(Step::Left)),
        Key::Right | Key::KP_Right if grid && query_empty => Some(Command::Step(Step::Right)),
        Key::Page_Up | Key::KP_Page_Up => Some(Command::Step(Step::PageUp)),
        Key::Page_Down | Key::KP_Page_Down => Some(Command::Step(Step::PageDown)),
        Key::Return | Key::KP_Enter | Key::ISO_Enter if shift => Some(Command::Secondary),
        Key::Return | Key::KP_Enter | Key::ISO_Enter => Some(Command::Primary),
        Key::k | Key::K if control => Some(Command::Actions),
        Key::Tab if !control && !shift && !alt => Some(Command::Open),
        Key::BackSpace if query_empty && !control && !alt => Some(Command::BackspaceEmpty),
        _ if alt && !control => nth(key).map(Command::Nth),
        _ => None,
    }
}

fn nth(key: Key) -> Option<u8> {
    let digit = key.to_unicode()?.to_digit(10)?;
    u8::try_from(digit).ok().filter(|digit| *digit >= 1)
}

#[cfg(test)]
#[path = "../tests/unit/keys.rs"]
pub(crate) mod tests;

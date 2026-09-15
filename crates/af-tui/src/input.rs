use crossterm::event::{KeyCode, KeyModifiers};

/// A key press after mapping. Printable characters stay `CharInput` so text
/// fields receive them verbatim; each context decides what they mean.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Quit,
    TabNext,
    TabPrev,
    ScrollDown,
    ScrollUp,
    ScrollPageDown,
    ScrollPageUp,
    Top,
    Bottom,
    Enter,
    Back,
    Backspace,
    Left,
    Right,
    CharInput(char),
    None,
}

pub fn map_key(code: KeyCode, mods: KeyModifiers) -> Action {
    let ctrl = mods.contains(KeyModifiers::CONTROL);
    match code {
        KeyCode::Char('c') if ctrl => Action::Quit,
        KeyCode::Char('d') if ctrl => Action::ScrollPageDown,
        KeyCode::Char('u') if ctrl => Action::ScrollPageUp,

        KeyCode::Tab       => Action::TabNext,
        KeyCode::BackTab   => Action::TabPrev,
        KeyCode::Down      => Action::ScrollDown,
        KeyCode::Up        => Action::ScrollUp,
        KeyCode::Right     => Action::Right,
        KeyCode::Left      => Action::Left,
        KeyCode::PageDown  => Action::ScrollPageDown,
        KeyCode::PageUp    => Action::ScrollPageUp,
        KeyCode::Home      => Action::Top,
        KeyCode::End       => Action::Bottom,
        KeyCode::Enter     => Action::Enter,
        KeyCode::Esc       => Action::Back,
        KeyCode::Backspace => Action::Backspace,

        KeyCode::Char(c) if !ctrl => Action::CharInput(c),
        _ => Action::None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_ctrl_combos_before_characters() {
        assert_eq!(map_key(KeyCode::Char('c'), KeyModifiers::CONTROL), Action::Quit);
        assert_eq!(map_key(KeyCode::Char('c'), KeyModifiers::NONE), Action::CharInput('c'));
        assert_eq!(map_key(KeyCode::Char('G'), KeyModifiers::SHIFT), Action::CharInput('G'));
        assert_eq!(map_key(KeyCode::Home, KeyModifiers::NONE), Action::Top);
    }
}

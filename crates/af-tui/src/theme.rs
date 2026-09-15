use std::sync::atomic::{AtomicU8, Ordering};

use af_core::config::schema::ThemeName;
use ratatui::style::{Color, Modifier, Style};
use ratatui::widgets::{Block, BorderType, Borders};

struct Palette {
    accent:         Color,
    accent_dim:     Color,
    text:           Color,
    text_secondary: Color,
    text_muted:     Color,
    /// Render muted text with the terminal's dim attribute instead of a colour.
    dim_muted:      bool,
    border:         Color,
    bg_selected:    Color,
    success:        Color,
    warning:        Color,
    error:          Color,
    favorite:       Color,
}

const DEFAULT: Palette = Palette {
    accent:         Color::Rgb(99, 179, 237),
    accent_dim:     Color::Rgb(49, 130, 206),
    text:           Color::Rgb(237, 242, 247),
    text_secondary: Color::Rgb(160, 174, 192),
    text_muted:     Color::Rgb(112, 128, 150),
    dim_muted:      false,
    border:         Color::Rgb(55, 65, 85),
    bg_selected:    Color::Rgb(30, 41, 59),
    success:        Color::Rgb(72, 187, 120),
    warning:        Color::Rgb(237, 137, 54),
    error:          Color::Rgb(252, 129, 129),
    favorite:       Color::Rgb(246, 135, 179),
};

const CATPPUCCIN_MOCHA: Palette = Palette {
    accent:         Color::Rgb(203, 166, 247), // mauve
    accent_dim:     Color::Rgb(180, 190, 254), // lavender
    text:           Color::Rgb(205, 214, 244), // text
    text_secondary: Color::Rgb(166, 173, 200), // subtext0
    text_muted:     Color::Rgb(127, 132, 156), // overlay1
    dim_muted:      false,
    border:         Color::Rgb(69, 71, 90),    // surface1
    bg_selected:    Color::Rgb(49, 50, 68),    // surface0
    success:        Color::Rgb(166, 227, 161), // green
    warning:        Color::Rgb(250, 179, 135), // peach
    error:          Color::Rgb(243, 139, 168), // red
    favorite:       Color::Rgb(245, 194, 231), // pink
};

/// The terminal's own palette, so colours follow its theme (e.g. matugen).
const TERMINAL: Palette = Palette {
    accent:         Color::Blue,
    accent_dim:     Color::Cyan,
    text:           Color::Reset,
    text_secondary: Color::Reset,
    text_muted:     Color::Reset,
    dim_muted:      true,
    border:         Color::DarkGray,
    bg_selected:    Color::DarkGray,
    success:        Color::Green,
    warning:        Color::Yellow,
    error:          Color::Red,
    favorite:       Color::Red,
};

static CURRENT: AtomicU8 = AtomicU8::new(0);

fn palette() -> &'static Palette {
    match CURRENT.load(Ordering::Relaxed) {
        1 => &CATPPUCCIN_MOCHA,
        2 => &TERMINAL,
        _ => &DEFAULT,
    }
}

pub struct Theme;

impl Theme {
    pub fn set(name: ThemeName) {
        let idx = match name {
            ThemeName::Default         => 0,
            ThemeName::CatppuccinMocha => 1,
            ThemeName::Terminal        => 2,
        };
        CURRENT.store(idx, Ordering::Relaxed);
    }

    pub fn normal() -> Style {
        Style::default().fg(palette().text)
    }

    pub fn secondary() -> Style {
        Style::default().fg(palette().text_secondary)
    }

    pub fn muted() -> Style {
        let p = palette();
        let style = Style::default().fg(p.text_muted);
        if p.dim_muted { style.add_modifier(Modifier::DIM) } else { style }
    }

    pub fn accent() -> Style {
        Style::default().fg(palette().accent)
    }

    pub fn accent_bold() -> Style {
        Self::accent().add_modifier(Modifier::BOLD)
    }

    pub fn selected() -> Style {
        Style::default()
            .fg(palette().text)
            .bg(palette().bg_selected)
            .add_modifier(Modifier::BOLD)
    }

    pub fn tab_active() -> Style {
        Self::accent_bold()
    }

    pub fn tab_inactive() -> Style {
        Self::muted()
    }

    pub fn border() -> Style {
        Style::default().fg(palette().border)
    }

    pub fn border_focused() -> Style {
        Style::default().fg(palette().accent_dim)
    }

    pub fn success() -> Style {
        Style::default().fg(palette().success)
    }

    pub fn warning() -> Style {
        Style::default().fg(palette().warning)
    }

    pub fn error() -> Style {
        Style::default().fg(palette().error)
    }

    pub fn favorite() -> Style {
        Style::default().fg(palette().favorite)
    }

    /// Rounded panel border.
    pub fn block() -> Block<'static> {
        Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Self::border())
    }

    /// Rounded border for the focused panel or an overlay.
    pub fn block_focused() -> Block<'static> {
        Self::block().border_style(Self::border_focused())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switching_theme_changes_palette() {
        Theme::set(ThemeName::CatppuccinMocha);
        assert_eq!(Theme::accent().fg, Some(Color::Rgb(203, 166, 247)));
        Theme::set(ThemeName::Terminal);
        assert!(Theme::muted().add_modifier.contains(Modifier::DIM));
        Theme::set(ThemeName::Default);
        assert_eq!(Theme::accent().fg, Some(Color::Rgb(99, 179, 237)));
    }
}

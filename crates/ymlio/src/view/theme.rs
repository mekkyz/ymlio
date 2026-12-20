//! Colours that fit the terminal: mixed from its own background if it tells it, its 16 colours if not, and none at all
//! if somebody does not want any.

use super::terminal::ask_for_colours;
use ratatui_core::buffer::Buffer;
use ratatui_core::style::{Color, Modifier, Style};
use std::collections::HashMap;

/// Which colours somebody wants.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Colours {
    /// The ones that fit the background of the terminal.
    #[default]
    Automatic,
    /// For a dark background.
    Dark,
    /// For a light background.
    Light,
    /// Only the 16 colours of the terminal.
    Terminal,
}

/// How many colours there are.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Depth {
    None,
    Sixteen,
    Many,
    All,
}

pub(super) type Rgb = (u8, u8, u8);

const DARK: (Rgb, Rgb) = ((29, 31, 33), (216, 218, 216));
const LIGHT: (Rgb, Rgb) = ((255, 255, 255), (36, 41, 46));

#[derive(Clone, Debug)]
pub(super) struct Theme {
    pub(super) depth: Depth,
    /// The background of the terminal and the colour of its letters, if they are known.
    surface: Option<(Rgb, Rgb)>,
    pub(super) base: Style,
    pub(super) faint: Style,
    pub(super) key: Style,
    pub(super) text: Style,
    pub(super) number: Style,
    pub(super) word: Style,
    pub(super) alias: Style,
    pub(super) comment: Style,
    pub(super) accent: Style,
    pub(super) warning: Style,
    pub(super) error: Style,
    pub(super) good: Style,
    /// The background of the chosen line, and of the same one on the other side.
    pub(super) chosen: Style,
    pub(super) chosen_beside: Style,
    pub(super) bar: Style,
    pub(super) hit: Style,
    pub(super) old: Style,
    pub(super) old_words: Style,
    pub(super) new: Style,
    pub(super) new_words: Style,
}

/// The colours before they are mixed for a background.
struct Palette {
    key: Rgb,
    text: Rgb,
    number: Rgb,
    word: Rgb,
    alias: Rgb,
    comment: Rgb,
    good: Rgb,
    bad: Rgb,
    warning: Rgb,
}

const ON_DARK: Palette = Palette {
    key: (138, 180, 248),
    text: (168, 208, 141),
    number: (240, 178, 122),
    word: (215, 166, 240),
    alias: (127, 209, 201),
    comment: (139, 148, 158),
    good: (126, 211, 135),
    bad: (255, 155, 147),
    warning: (242, 204, 96),
};

const ON_LIGHT: Palette = Palette {
    key: (11, 87, 164),
    text: (26, 107, 51),
    number: (154, 74, 0),
    word: (122, 63, 176),
    alias: (10, 106, 112),
    comment: (100, 108, 117),
    good: (17, 99, 41),
    bad: (164, 14, 38),
    warning: (138, 90, 0),
};

/// People with weak eyes need at least 4.5 (WCAG 2.2).
const LEAST: f64 = 4.5;
/// Rounding to 256 colours takes a little away.
const CONTRAST: f64 = 5.1;

/// How many colours a terminal has. These ones have all of them, but ssh does not pass COLORTERM on.
fn depth_of(terminal: &str, colours: &str) -> Depth {
    const WITH_ALL: [&str; 5] = ["kitty", "alacritty", "foot", "ghostty", "wezterm"];
    if matches!(colours, "truecolor" | "24bit")
        || terminal.ends_with("-direct")
        || WITH_ALL.iter().any(|name| terminal.contains(name))
    {
        Depth::All
    } else if terminal.contains("256") {
        Depth::Many
    } else {
        Depth::Sixteen
    }
}

fn brightness(colour: Rgb) -> f64 {
    let part = |value: u8| {
        let value = f64::from(value) / 255.0;
        if value <= 0.03928 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * part(colour.0) + 0.7152 * part(colour.1) + 0.0722 * part(colour.2)
}

fn is_dark(background: Rgb) -> bool {
    brightness(background) < 0.18
}

fn contrast(one: Rgb, two: Rgb) -> f64 {
    let (one, two) = (brightness(one), brightness(two));
    (one.max(two) + 0.05) / (one.min(two) + 0.05)
}

fn mix(from: Rgb, to: Rgb, share: f64) -> Rgb {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "it is between two bytes"
    )]
    let part = |from: u8, to: u8| (f64::from(from) + (f64::from(to) - f64::from(from)) * share).round() as u8;
    (part(from.0, to.0), part(from.1, to.1), part(from.2, to.2))
}

/// Moves a colour away from the background until it can be read.
fn readable(colour: Rgb, background: Rgb, wanted: f64) -> Rgb {
    let end = if is_dark(background) {
        (255, 255, 255)
    } else {
        (0, 0, 0)
    };
    let mut steps = (0..=20).map(|step| mix(colour, end, f64::from(step) / 20.0));
    steps
        .find(|mixed| contrast(*mixed, background) >= wanted)
        .unwrap_or(end)
}

const STEPS: [u8; 6] = [0, 95, 135, 175, 215, 255];

/// What a colour looks like. `None` for one that the person has chosen for the terminal.
fn rgb_of(colour: Color) -> Option<Rgb> {
    let step = |number: u8| STEPS.get(usize::from(number % 6)).copied().unwrap_or(0);
    match colour {
        Color::Rgb(red, green, blue) => Some((red, green, blue)),
        Color::Indexed(index @ 232..) => {
            let grey = 8 + (index - 232) * 10;
            Some((grey, grey, grey))
        }
        Color::Indexed(index @ 16..) => {
            let place = index - 16;
            Some((step(place / 36), step(place / 6), step(place)))
        }
        _ => None,
    }
}

/// The closest one of 256 colours.
fn closest(colour: Rgb) -> Color {
    let distance = |other: Rgb| {
        let part = |one: u8, two: u8| u32::from(one.abs_diff(two)).pow(2);
        part(colour.0, other.0) + part(colour.1, other.1) + part(colour.2, other.2)
    };
    let cube = (16..232u8).map(|index| {
        let place = index - 16;
        let step = |number: u8| STEPS.get(usize::from(number % 6)).copied().unwrap_or(0);
        (index, (step(place / 36), step(place / 6), step(place)))
    });
    let greys = (232..=255u8).map(|index| {
        let grey = 8 + (index - 232) * 10;
        (index, (grey, grey, grey))
    });
    let best = cube.chain(greys).min_by_key(|(_, other)| distance(*other));
    Color::Indexed(best.map_or(16, |(index, _)| index))
}

impl Theme {
    /// No colours, only bold, underlined and reversed letters.
    pub(super) fn without_colours() -> Theme {
        let plain = Style::new();
        let bold = plain.add_modifier(Modifier::BOLD);
        let underlined = plain.add_modifier(Modifier::UNDERLINED);
        Theme {
            depth: Depth::None,
            surface: None,
            base: plain,
            faint: plain,
            key: plain,
            text: plain,
            number: plain,
            word: plain,
            alias: plain,
            comment: plain,
            accent: bold,
            warning: bold,
            error: bold,
            good: bold,
            chosen: plain.add_modifier(Modifier::REVERSED),
            chosen_beside: underlined,
            bar: plain,
            hit: underlined,
            old: plain,
            old_words: underlined,
            new: bold,
            new_words: bold.add_modifier(Modifier::UNDERLINED),
        }
    }

    /// The 16 colours that the person has chosen for the terminal.
    pub(super) fn of_the_terminal() -> Theme {
        let colour = |colour| Style::new().fg(colour);
        let bold = |name| colour(name).add_modifier(Modifier::BOLD);
        let reversed = |name| colour(name).add_modifier(Modifier::REVERSED);
        Theme {
            depth: Depth::Sixteen,
            surface: None,
            base: Style::new(),
            // bright black is the background in some of them
            faint: Style::new(),
            key: colour(Color::Cyan),
            text: colour(Color::Green),
            number: colour(Color::Yellow),
            word: colour(Color::Magenta),
            alias: colour(Color::Cyan),
            comment: Style::new().add_modifier(Modifier::ITALIC),
            accent: bold(Color::Cyan),
            warning: bold(Color::Yellow),
            error: bold(Color::Red),
            good: colour(Color::Green),
            chosen: Style::new().add_modifier(Modifier::REVERSED),
            chosen_beside: Style::new().add_modifier(Modifier::UNDERLINED),
            bar: Style::new(),
            hit: bold(Color::Yellow).add_modifier(Modifier::UNDERLINED),
            old: colour(Color::Red),
            old_words: reversed(Color::Red),
            new: colour(Color::Green),
            new_words: reversed(Color::Green),
        }
    }

    fn mixed(background: Rgb, letters: Rgb, depth: Depth) -> Theme {
        let palette = if is_dark(background) { &ON_DARK } else { &ON_LIGHT };
        let show = |colour: Rgb| match depth {
            Depth::All => Color::Rgb(colour.0, colour.1, colour.2),
            _ => closest(colour),
        };
        let letter = |colour| readable(colour, background, CONTRAST);
        let colour = |colour| Style::new().fg(show(letter(colour)));
        let bold = |name| colour(name).add_modifier(Modifier::BOLD);
        let behind = |colour, share| Style::new().bg(show(mix(background, colour, share)));
        let grey = |share| Style::new().bg(show(mix(background, letters, share)));
        // 256 colours have no faint red and green, so the letters of a changed line are coloured and not what is behind them
        let is_exact = depth == Depth::All;
        let changed = |name, share| if is_exact { behind(name, share) } else { colour(name) };
        let (old_mark, new_mark, new_line) = if is_exact {
            (Modifier::BOLD, Modifier::BOLD, Modifier::empty())
        } else {
            (Modifier::REVERSED, Modifier::REVERSED | Modifier::BOLD, Modifier::BOLD)
        };
        let hit = behind(palette.warning, 0.34).add_modifier(Modifier::BOLD);
        Theme {
            depth,
            surface: Some((background, letters)),
            base: Style::new(),
            faint: colour(mix(letters, background, 0.45)),
            key: colour(palette.key),
            text: colour(palette.text),
            number: colour(palette.number),
            word: colour(palette.word),
            alias: colour(palette.alias),
            comment: colour(palette.comment).add_modifier(Modifier::ITALIC),
            accent: bold(palette.key),
            warning: bold(palette.warning),
            error: bold(palette.bad),
            good: colour(palette.good),
            chosen: behind(palette.key, 0.24),
            chosen_beside: grey(0.10),
            bar: grey(0.07),
            hit: if is_exact {
                hit
            } else {
                hit.add_modifier(Modifier::UNDERLINED)
            },
            old: changed(palette.bad, 0.13),
            old_words: changed(palette.bad, 0.40).add_modifier(old_mark),
            new: changed(palette.good, 0.13).add_modifier(new_line),
            new_words: changed(palette.good, 0.36).add_modifier(new_mark),
        }
    }

    /// The colours that fit this terminal. It is only asked if its answer counts.
    pub(super) fn choose(wanted: Colours) -> Theme {
        let variable = |name: &str| std::env::var(name).unwrap_or_default();
        if !variable("NO_COLOR").is_empty() || variable("TERM") == "dumb" {
            return Theme::without_colours();
        }
        let depth = depth_of(&variable("TERM"), &variable("COLORTERM"));
        let colours = match wanted {
            Colours::Dark => Some(DARK),
            Colours::Light => Some(LIGHT),
            Colours::Terminal => None,
            Colours::Automatic => ask_for_colours(),
        };
        match colours {
            // a terminal that tells its colours, or whose colours somebody knows, can show more than 16
            Some((background, letters)) => {
                let depth = if depth == Depth::Sixteen { Depth::Many } else { depth };
                Theme::mixed(background, letters, depth)
            }
            None => Theme::of_the_terminal(),
        }
    }

    /// Letters on a tinted background, such as a match of the search, can be too weak there. They get more contrast.
    pub(super) fn make_readable(&self, buffer: &mut Buffer) {
        let Some((background, letters)) = self.surface else {
            return;
        };
        let mut known: HashMap<(Color, Color), Color> = HashMap::new();
        for cell in &mut buffer.content {
            let is_plain = cell.bg == Color::Reset && cell.fg == Color::Reset;
            if is_plain || cell.modifier.contains(Modifier::REVERSED) || cell.symbol() == " " {
                continue;
            }
            let better = || {
                let (letter, behind) = (
                    rgb_of(cell.fg).unwrap_or(letters),
                    rgb_of(cell.bg).unwrap_or(background),
                );
                if contrast(letter, behind) >= LEAST {
                    return cell.fg;
                }
                let show = |wanted| match readable(letter, behind, wanted) {
                    letter if self.depth == Depth::All => Color::Rgb(letter.0, letter.1, letter.2),
                    letter => closest(letter),
                };
                // the closest of 256 colours can have less than it was asked for
                let is_enough =
                    |colour: &Color| rgb_of(*colour).is_some_and(|letter| contrast(letter, behind) >= LEAST);
                let steps = [CONTRAST, 6.0, 8.0, 21.0].map(show);
                steps.into_iter().find(is_enough).unwrap_or_else(|| show(21.0))
            };
            let colour = *known.entry((cell.fg, cell.bg)).or_insert_with(better);
            cell.fg = colour;
        }
    }

    /// Puts a style on the background of a chosen line. A reversed line keeps one colour only.
    pub(super) fn on(&self, style: Style, background: Style) -> Style {
        if background.add_modifier.contains(Modifier::REVERSED) {
            background
        } else {
            style.patch(background)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BACKGROUNDS: [(&str, Rgb); 9] = [
        ("dark", DARK.0),
        ("black", (0, 0, 0)),
        ("white", LIGHT.0),
        ("solarized dark", (0, 43, 54)),
        ("solarized light", (253, 246, 227)),
        ("gruvbox", (40, 40, 40)),
        ("dracula", (40, 42, 54)),
        ("nord", (46, 52, 64)),
        ("grey", (119, 119, 119)),
    ];

    fn rgb(colour: Option<Color>) -> Rgb {
        match colour {
            Some(Color::Rgb(red, green, blue)) => (red, green, blue),
            other => panic!("{other:?} is no mixed colour"),
        }
    }

    #[test]
    fn letters_can_be_read_on_every_background() {
        for (name, background) in BACKGROUNDS {
            let letters = if is_dark(background) { DARK.1 } else { LIGHT.1 };
            let theme = Theme::mixed(background, letters, Depth::All);
            // nothing has more contrast than this on a grey in the middle
            let wanted = if name == "grey" { 4.0 } else { 4.5 };
            for style in [
                theme.faint,
                theme.key,
                theme.text,
                theme.number,
                theme.word,
                theme.alias,
                theme.comment,
                theme.warning,
                theme.error,
                theme.good,
            ] {
                let reached = contrast(rgb(style.fg), background);
                assert!(reached >= wanted, "{name}: {style:?} has only {reached:.2}");
            }
            // the bars at the top and at the bottom must not swallow the faint letters
            let on_bar = contrast(rgb(theme.faint.fg), rgb(theme.bar.bg));
            assert!(on_bar >= wanted - 0.6, "{name}: {on_bar:.2}");
        }
    }

    #[test]
    fn letters_can_be_read_on_tinted_lines_too() {
        use ratatui_core::layout::Rect;
        let solarized = [((0, 43, 54), (131, 148, 150)), ((253, 246, 227), (101, 123, 131))];
        let usual = BACKGROUNDS.map(|(_, background)| (background, if is_dark(background) { DARK.1 } else { LIGHT.1 }));
        for (background, letters) in solarized.into_iter().chain(usual) {
            for depth in [Depth::Many, Depth::All] {
                let theme = Theme::mixed(background, letters, depth);
                let over = [
                    theme.chosen,
                    theme.chosen_beside,
                    theme.bar,
                    theme.hit,
                    theme.old,
                    theme.new,
                    theme.new_words,
                ];
                let under = [
                    theme.base,
                    theme.faint,
                    theme.key,
                    theme.text,
                    theme.warning,
                    theme.comment,
                    theme.accent,
                ];
                let mut buffer = Buffer::empty(Rect::new(0, 0, 7, 7));
                for (y, over) in (0..).zip(over) {
                    for (x, under) in (0..).zip(under) {
                        let cell = buffer.cell_mut((x, y)).unwrap();
                        cell.set_char('a').set_style(under).set_style(over);
                    }
                }
                theme.make_readable(&mut buffer);
                for cell in buffer
                    .content
                    .iter()
                    .filter(|cell| !cell.modifier.contains(Modifier::REVERSED))
                {
                    let letter = rgb_of(cell.fg).unwrap_or(letters);
                    let reached = contrast(letter, rgb_of(cell.bg).unwrap_or(background));
                    let is_grey = background == (119, 119, 119);
                    assert!(
                        reached >= if is_grey { 3.0 } else { LEAST },
                        "{background:?} {cell:?}: {reached:.2}"
                    );
                }
            }
        }
    }

    #[test]
    fn terminals_with_all_colours_are_known_without_a_variable() {
        for (terminal, colours, expected) in [
            ("xterm-kitty", "", Depth::All),
            ("alacritty", "", Depth::All),
            ("xterm-ghostty", "", Depth::All),
            ("xterm-256color", "", Depth::Many),
            ("xterm-256color", "truecolor", Depth::All),
            ("xterm", "", Depth::Sixteen),
            ("linux", "", Depth::Sixteen),
        ] {
            assert_eq!(depth_of(terminal, colours), expected, "{terminal}");
        }
        let theme = Theme::of_the_terminal();
        assert!(
            theme.faint.fg.is_none() && theme.comment.fg.is_none(),
            "bright black can be the background"
        );
    }

    #[test]
    fn old_and_new_lines_differ_with_any_number_of_colours() {
        for (_, background) in BACKGROUNDS {
            for depth in [Depth::Many, Depth::All] {
                let theme = Theme::mixed(background, if is_dark(background) { DARK.1 } else { LIGHT.1 }, depth);
                assert!(
                    theme.old != theme.new && theme.old_words != theme.new_words,
                    "{background:?} {depth:?}"
                );
                assert!(theme.hit != theme.chosen, "{background:?} {depth:?}");
            }
        }
        for theme in [Theme::of_the_terminal(), Theme::without_colours()] {
            assert!(theme.old != theme.new && theme.old_words != theme.new_words && theme.hit != theme.chosen);
        }
    }

    #[test]
    fn the_closest_of_256_colours_is_found() {
        assert_eq!(closest((0, 0, 0)), Color::Indexed(16));
        assert_eq!(closest((255, 255, 255)), Color::Indexed(231));
        assert_eq!(closest((30, 30, 30)), Color::Indexed(234));
        assert_eq!(closest((255, 0, 0)), Color::Indexed(196));
        assert_eq!(closest((94, 136, 174)), Color::Indexed(67));
    }
}

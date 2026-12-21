//! Cell attributes, SGR parsing and styled-line folding for the VT screen.

/// A terminal colour as requested by SGR: default, an indexed palette entry,
/// or a direct RGB triple.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AnsiColor {
    #[default]
    Default,
    Indexed(u8),
    Rgb(u8, u8, u8),
}

/// The attributes a printed cell carries. The GUI maps these onto theme
/// colours; `render_lines` still returns plain text for tests and tooling.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CellStyle {
    pub fg: AnsiColor,
    pub bg: AnsiColor,
    pub bold: bool,
    pub dim: bool,
    pub italic: bool,
    pub underline: bool,
    pub reverse: bool,
}

impl CellStyle {
    /// A blank cell still shows something when it has a background colour or
    /// reverse video (which fills the cell with the foreground colour), so
    /// such cells must not be trimmed off the end of a row.
    pub(super) fn paints_background(&self) -> bool {
        self.bg != AnsiColor::Default || self.reverse
    }
}

/// A run of neighbouring cells that share one style.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StyledSpan {
    pub text: String,
    pub style: CellStyle,
}

/// One rendered line with its styled spans; trailing blank cells are dropped
/// just like [`super::TerminalScreen::render_lines`] trims them.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct StyledLine {
    pub text: String,
    pub spans: Vec<StyledSpan>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Cell {
    pub(super) ch: char,
    pub(super) style: CellStyle,
}

impl Cell {
    pub(super) const fn blank() -> Self {
        Self {
            ch: ' ',
            style: CellStyle {
                fg: AnsiColor::Default,
                bg: AnsiColor::Default,
                bold: false,
                dim: false,
                italic: false,
                underline: false,
                reverse: false,
            },
        }
    }
}

/// Apply one SGR parameter list (`...m` body) to the active style.
pub(super) fn apply_sgr(style: &mut CellStyle, body: &str) {
    if body.is_empty() {
        *style = CellStyle::default();
        return;
    }
    // Semicolon and colon forms are both used in the wild (`38;5;196`,
    // `38:5:196`); flattening them covers both.
    let codes: Vec<usize> = body
        .split([';', ':'])
        .map(|part| part.parse::<usize>().unwrap_or(0))
        .collect();
    let mut index = 0;
    while index < codes.len() {
        let code = codes[index];
        match code {
            0 => *style = CellStyle::default(),
            1 => style.bold = true,
            2 => style.dim = true,
            3 => style.italic = true,
            4 => style.underline = true,
            7 => style.reverse = true,
            22 => {
                style.bold = false;
                style.dim = false;
            }
            23 => style.italic = false,
            24 => style.underline = false,
            27 => style.reverse = false,
            30..=37 => style.fg = AnsiColor::Indexed((code - 30) as u8),
            38 => {
                if let Some((color, consumed)) = extended_color(&codes[index + 1..]) {
                    style.fg = color;
                    index += consumed;
                }
            }
            39 => style.fg = AnsiColor::Default,
            40..=47 => style.bg = AnsiColor::Indexed((code - 40) as u8),
            48 => {
                if let Some((color, consumed)) = extended_color(&codes[index + 1..]) {
                    style.bg = color;
                    index += consumed;
                }
            }
            49 => style.bg = AnsiColor::Default,
            90..=97 => style.fg = AnsiColor::Indexed((code - 90 + 8) as u8),
            100..=107 => style.bg = AnsiColor::Indexed((code - 100 + 8) as u8),
            _ => {}
        }
        index += 1;
    }
}

fn extended_color(rest: &[usize]) -> Option<(AnsiColor, usize)> {
    match rest.first().copied()? {
        5 => {
            let value = (*rest.get(1)?).min(255) as u8;
            Some((AnsiColor::Indexed(value), 2))
        }
        2 => {
            let red = (*rest.get(1)?).min(255) as u8;
            let green = (*rest.get(2)?).min(255) as u8;
            let blue = (*rest.get(3)?).min(255) as u8;
            Some((AnsiColor::Rgb(red, green, blue), 4))
        }
        _ => None,
    }
}

pub(super) fn styled_row(row: &[Cell]) -> StyledLine {
    let mut end = row.len();
    while end > 0 && row[end - 1].ch == ' ' && !row[end - 1].style.paints_background() {
        end -= 1;
    }
    let mut text = String::new();
    let mut spans: Vec<StyledSpan> = Vec::new();
    for cell in &row[..end] {
        if cell.ch == '\0' {
            continue;
        }
        text.push(cell.ch);
        match spans.last_mut() {
            Some(span) if span.style == cell.style => span.text.push(cell.ch),
            _ => spans.push(StyledSpan {
                text: cell.ch.to_string(),
                style: cell.style,
            }),
        }
    }
    StyledLine { text, spans }
}

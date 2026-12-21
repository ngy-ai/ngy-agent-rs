//! A small VT screen: enough of the escape-sequence repertoire that PowerShell,
//! cmd, PSReadLine and ordinary CLI output draw correctly in the GUI terminal.

use unicode_width::UnicodeWidthChar;

mod style;

pub use style::{AnsiColor, CellStyle, StyledLine, StyledSpan};
use style::{Cell, apply_sgr, styled_row};

const HISTORY_LIMIT: usize = 2000;

#[derive(Debug, Clone)]
struct SavedScreen {
    grid: Vec<Vec<Cell>>,
    cursor_row: usize,
    cursor_col: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ParseState {
    Ground,
    Escape,
    Csi,
    Osc,
    OscEscape,
    Charset,
}

#[derive(Debug, Clone)]
pub struct TerminalScreen {
    cols: usize,
    rows: usize,
    grid: Vec<Vec<Cell>>,
    history: Vec<StyledLine>,
    cursor_row: usize,
    cursor_col: usize,
    wrap_pending: bool,
    saved_cursor: (usize, usize),
    cursor_visible: bool,
    alt_screen: bool,
    main_saved: Option<SavedScreen>,
    last_char: Option<char>,
    style: CellStyle,
    state: ParseState,
    csi: String,
}

impl TerminalScreen {
    pub fn new(rows: usize, cols: usize) -> Self {
        let rows = rows.max(1);
        let cols = cols.max(1);
        Self {
            cols,
            rows,
            grid: vec![vec![Cell::blank(); cols]; rows],
            history: Vec::new(),
            cursor_row: 0,
            cursor_col: 0,
            wrap_pending: false,
            saved_cursor: (0, 0),
            cursor_visible: true,
            alt_screen: false,
            main_saved: None,
            last_char: None,
            style: CellStyle::default(),
            state: ParseState::Ground,
            csi: String::new(),
        }
    }

    pub fn rows(&self) -> usize {
        self.rows
    }

    pub fn cols(&self) -> usize {
        self.cols
    }

    pub fn cursor(&self) -> (usize, usize) {
        (
            self.cursor_row,
            self.cursor_col.min(self.cols.saturating_sub(1)),
        )
    }

    pub fn cursor_visible(&self) -> bool {
        self.cursor_visible
    }

    pub fn is_alt_screen(&self) -> bool {
        self.alt_screen
    }

    pub fn history_len(&self) -> usize {
        self.history.len()
    }

    /// Clear the scrollback and the grid, keeping the cursor's current line at
    /// the top. That line is where the shell draws its prompt (path navigator
    /// included), so a local clear does not leave the terminal without one;
    /// the row's cells and cursor column stay as they were.
    pub fn clear_keeping_cursor_line(&mut self) {
        let row = self.grid[self.cursor_row].clone();
        let cursor_col = self.cursor_col;
        let rows = self.rows;
        let cols = self.cols;
        *self = Self::new(rows, cols);
        self.grid[0] = row;
        self.cursor_col = cursor_col.min(cols);
    }

    /// Resize the character grid, preserving as much content as fits.
    pub fn resize(&mut self, rows: usize, cols: usize) {
        let rows = rows.max(1);
        let cols = cols.max(1);
        if rows == self.rows && cols == self.cols {
            return;
        }
        let mut grid = vec![vec![Cell::blank(); cols]; rows];
        let copy_rows = rows.min(self.rows);
        let copy_cols = cols.min(self.cols);
        for (row, old_row) in self.grid.iter().take(copy_rows).enumerate() {
            grid[row][..copy_cols].copy_from_slice(&old_row[..copy_cols]);
        }
        sanitize_rows(&mut grid, cols);
        self.grid = grid;
        self.rows = rows;
        self.cols = cols;
        self.cursor_row = self.cursor_row.min(rows - 1);
        self.cursor_col = self.cursor_col.min(cols);
        self.wrap_pending = false;
    }

    /// Feed decoded terminal output. Escape sequences may span chunks.
    pub fn feed(&mut self, text: &str) {
        for ch in text.chars() {
            self.step(ch);
        }
    }

    /// What the terminal currently shows: scrollback first, then the grid up to
    /// the cursor row. Trailing spaces are trimmed so lines render cleanly.
    pub fn render_lines(&self) -> Vec<String> {
        let mut lines = Vec::new();
        if !self.alt_screen {
            lines.extend(self.history.iter().map(|line| line.text.clone()));
        }
        let mut last = self.cursor_row;
        for (index, row) in self.grid.iter().enumerate() {
            if !row_to_string(row).is_empty() {
                last = last.max(index);
            }
        }
        for row in self.grid.iter().take(last + 1) {
            lines.push(row_to_string(row));
        }
        if lines.is_empty() {
            lines.push(String::new());
        }
        lines
    }

    /// The same lines as [`Self::render_lines`], with SGR colours and
    /// attributes kept as runs so the GUI can tell typed text from lighter
    /// hints such as PSReadLine's predictive suggestion.
    pub fn render_styled_lines(&self) -> Vec<StyledLine> {
        let mut lines = Vec::new();
        if !self.alt_screen {
            lines.extend(self.history.iter().cloned());
        }
        let styled_rows: Vec<StyledLine> = self.grid.iter().map(|row| styled_row(row)).collect();
        let mut last = self.cursor_row;
        for (index, row) in styled_rows.iter().enumerate() {
            if !row.text.is_empty() {
                last = last.max(index);
            }
        }
        lines.extend(styled_rows.into_iter().take(last + 1));
        if lines.is_empty() {
            lines.push(StyledLine::default());
        }
        lines
    }

    /// Where the cursor sits inside [`Self::render_lines`]: the line index
    /// (including scrollback) and the character index within that line. When
    /// the cursor is past a trimmed line end this equals the character count.
    pub fn cursor_render_position(&self) -> (usize, usize) {
        let line = if self.alt_screen {
            self.cursor_row
        } else {
            self.history.len() + self.cursor_row
        };
        let row = &self.grid[self.cursor_row];
        let limit = self.cursor_col.min(self.cols);
        let chars_before = row
            .iter()
            .take(limit)
            .filter(|cell| cell.ch != '\0')
            .count();
        let line_chars = styled_row(row).text.chars().count();
        (line, chars_before.min(line_chars))
    }

    fn step(&mut self, ch: char) {
        match self.state {
            ParseState::Ground => self.step_ground(ch),
            ParseState::Escape => self.step_escape(ch),
            ParseState::Charset => self.state = ParseState::Ground,
            ParseState::Osc => {
                if ch == '\x07' {
                    self.state = ParseState::Ground;
                } else if ch == '\x1b' {
                    self.state = ParseState::OscEscape;
                }
            }
            ParseState::OscEscape => {
                if ch == '\\' {
                    self.state = ParseState::Ground;
                } else {
                    self.state = ParseState::Osc;
                }
            }
            ParseState::Csi => {
                if ('\x40'..='\x7e').contains(&ch) {
                    let raw = std::mem::take(&mut self.csi);
                    self.state = ParseState::Ground;
                    self.apply_csi(&raw, ch);
                } else if self.csi.len() < 64 {
                    self.csi.push(ch);
                }
            }
        }
    }

    fn step_ground(&mut self, ch: char) {
        match ch {
            '\x1b' => {
                self.wrap_pending = false;
                self.state = ParseState::Escape;
            }
            '\r' => {
                self.wrap_pending = false;
                self.cursor_col = 0;
            }
            '\n' | '\x0b' | '\x0c' => self.line_feed(),
            '\x08' => {
                self.wrap_pending = false;
                self.cursor_col = self.cursor_col.saturating_sub(1);
            }
            '\t' => {
                self.wrap_pending = false;
                let next = (self.cursor_col / 8 + 1) * 8;
                self.cursor_col = next.min(self.cols.saturating_sub(1));
            }
            '\x07' => {}
            character if (character as u32) < 0x20 || character == '\x7f' => {}
            character => self.print_char(character),
        }
    }

    fn step_escape(&mut self, ch: char) {
        self.state = ParseState::Ground;
        match ch {
            '[' => {
                self.csi.clear();
                self.state = ParseState::Csi;
            }
            ']' => self.state = ParseState::Osc,
            '(' | ')' | '*' | '+' | '#' => self.state = ParseState::Charset,
            '7' => self.save_cursor(),
            '8' => self.restore_cursor(),
            'D' => self.line_feed(),
            'E' => {
                self.cursor_col = 0;
                self.line_feed();
            }
            'M' => {
                if self.cursor_row == 0 {
                    self.scroll_down(1);
                } else {
                    self.cursor_row -= 1;
                }
            }
            'c' => {
                self.cursor_row = 0;
                self.cursor_col = 0;
                self.clear_all();
            }
            _ => {}
        }
    }

    fn apply_csi(&mut self, raw: &str, final_char: char) {
        let (private, body) = match raw.chars().next() {
            Some(marker @ ('?' | '>' | '!' | '=')) => (Some(marker), &raw[1..]),
            _ => (None, raw),
        };
        let params: Vec<Option<usize>> = body
            .split(';')
            .map(|part| part.parse::<usize>().ok())
            .collect();
        let first = self.param_or(&params, 0, 1);
        let second = self.param_or(&params, 1, 1);
        let mode = self.param_raw(&params, 0);
        self.wrap_pending = false;
        match final_char {
            'A' => self.cursor_row = self.cursor_row.saturating_sub(first),
            'B' => self.cursor_row = (self.cursor_row + first).min(self.rows - 1),
            'C' => self.cursor_col = (self.cursor_col + first).min(self.cols.saturating_sub(1)),
            'D' => self.cursor_col = self.cursor_col.saturating_sub(first),
            'E' => {
                self.cursor_row = (self.cursor_row + first).min(self.rows - 1);
                self.cursor_col = 0;
            }
            'F' => {
                self.cursor_row = self.cursor_row.saturating_sub(first);
                self.cursor_col = 0;
            }
            'G' | '`' => self.cursor_col = (first - 1).min(self.cols.saturating_sub(1)),
            'd' => self.cursor_row = (first - 1).min(self.rows - 1),
            'H' | 'f' => {
                self.cursor_row = (first - 1).min(self.rows - 1);
                self.cursor_col = (second - 1).min(self.cols.saturating_sub(1));
            }
            'J' => self.erase_display(mode),
            'K' => self.erase_line(mode),
            'L' => self.insert_lines(first),
            'M' => self.delete_lines(first),
            'P' => self.delete_chars(first),
            '@' => self.insert_chars(first),
            'X' => self.erase_chars(first),
            'S' => self.scroll_up(first),
            'T' => self.scroll_down(first),
            'b' => {
                if let Some(last) = self.last_char {
                    for _ in 0..first.min(1024) {
                        self.print_char(last);
                    }
                }
            }
            's' => self.save_cursor(),
            'u' => self.restore_cursor(),
            'h' | 'l' if private == Some('?') => {
                let enable = final_char == 'h';
                self.set_private_mode(mode, enable);
            }
            'm' if private.is_none() => apply_sgr(&mut self.style, body),
            _ => {}
        }
    }

    fn set_private_mode(&mut self, mode: usize, enable: bool) {
        match mode {
            25 => self.cursor_visible = enable,
            47 | 1047 | 1049 => {
                if enable && !self.alt_screen {
                    self.alt_screen = true;
                    if mode == 1049 {
                        self.main_saved = Some(SavedScreen {
                            grid: self.grid.clone(),
                            cursor_row: self.cursor_row,
                            cursor_col: self.cursor_col,
                        });
                    }
                    self.grid = vec![vec![Cell::blank(); self.cols]; self.rows];
                    self.cursor_row = 0;
                    self.cursor_col = 0;
                } else if !enable && self.alt_screen {
                    self.alt_screen = false;
                    if let Some(saved) = self.main_saved.take() {
                        self.grid = saved.grid;
                        self.cursor_row = saved.cursor_row.min(self.rows - 1);
                        self.cursor_col = saved.cursor_col.min(self.cols);
                    } else {
                        self.grid = vec![vec![Cell::blank(); self.cols]; self.rows];
                        self.cursor_row = 0;
                        self.cursor_col = 0;
                    }
                }
            }
            _ => {}
        }
    }

    fn param_raw(&self, params: &[Option<usize>], index: usize) -> usize {
        params.get(index).and_then(|value| *value).unwrap_or(0)
    }

    fn param_or(&self, params: &[Option<usize>], index: usize, default: usize) -> usize {
        match params.get(index).and_then(|value| *value) {
            Some(value) if value > 0 => value,
            _ => default,
        }
    }

    fn print_char(&mut self, ch: char) {
        let Some(width) = ch.width() else {
            return;
        };
        if width == 0 {
            return;
        }
        self.last_char = Some(ch);
        if self.wrap_pending {
            self.line_feed();
            self.cursor_col = 0;
            self.wrap_pending = false;
        }
        if self.cols == 0 {
            return;
        }
        let width = if width > 1 && self.cols == 1 {
            1
        } else {
            width
        };
        if self.cursor_col + width > self.cols {
            self.line_feed();
            self.cursor_col = 0;
        }
        let style = self.style;
        let row = &mut self.grid[self.cursor_row];
        row[self.cursor_col] = Cell { ch, style };
        if width == 2 {
            row[self.cursor_col + 1] = Cell { ch: '\0', style };
        }
        self.cursor_col += width;
        if self.cursor_col >= self.cols {
            self.cursor_col = self.cols;
            self.wrap_pending = true;
        }
    }

    fn line_feed(&mut self) {
        self.wrap_pending = false;
        if self.cursor_col >= self.cols {
            self.cursor_col = self.cols.saturating_sub(1);
        }
        if self.cursor_row + 1 < self.rows {
            self.cursor_row += 1;
        } else {
            self.scroll_up(1);
        }
    }

    fn scroll_up(&mut self, count: usize) {
        let count = count.min(self.rows);
        for _ in 0..count {
            let top = self.grid.remove(0);
            if !self.alt_screen {
                let line = styled_row(&top);
                if !line.text.is_empty() || !self.history.is_empty() {
                    self.history.push(line);
                    if self.history.len() > HISTORY_LIMIT {
                        self.history.remove(0);
                    }
                }
            }
            self.grid.push(vec![self.blank_cell(); self.cols]);
        }
    }

    fn scroll_down(&mut self, count: usize) {
        let count = count.min(self.rows);
        for _ in 0..count {
            self.grid.pop();
            self.grid.insert(0, vec![self.blank_cell(); self.cols]);
        }
    }

    /// A blank cell carrying the current background colour (BCE): erasing or
    /// opening space while an SGR background is active paints the new cells.
    fn blank_cell(&self) -> Cell {
        let mut cell = Cell::blank();
        cell.style.bg = self.style.bg;
        cell
    }

    fn clear_all(&mut self) {
        let blank = self.blank_cell();
        for row in &mut self.grid {
            row.fill(blank);
        }
    }

    fn erase_display(&mut self, mode: usize) {
        let blank = self.blank_cell();
        match mode {
            0 => {
                self.erase_line(0);
                for row in self.grid.iter_mut().skip(self.cursor_row + 1) {
                    row.fill(blank);
                }
            }
            1 => {
                self.erase_line(1);
                for row in self.grid.iter_mut().take(self.cursor_row) {
                    row.fill(blank);
                }
            }
            _ => self.clear_all(),
        }
    }

    fn erase_line(&mut self, mode: usize) {
        let blank = self.blank_cell();
        let row = &mut self.grid[self.cursor_row];
        let col = self.cursor_col.min(self.cols.saturating_sub(1));
        match mode {
            0 => {
                for cell in row.iter_mut().skip(col) {
                    *cell = blank;
                }
            }
            1 => {
                for cell in row.iter_mut().take(col + 1) {
                    *cell = blank;
                }
            }
            _ => row.fill(blank),
        }
    }

    fn insert_lines(&mut self, count: usize) {
        let blank = self.blank_cell();
        let count = count.min(self.rows - self.cursor_row);
        for _ in 0..count {
            if self.cursor_row < self.grid.len() {
                self.grid.remove(self.rows - 1);
                self.grid.insert(self.cursor_row, vec![blank; self.cols]);
            }
        }
    }

    fn delete_lines(&mut self, count: usize) {
        let blank = self.blank_cell();
        let count = count.min(self.rows - self.cursor_row);
        for _ in 0..count {
            let index = self.cursor_row.min(self.grid.len() - 1);
            self.grid.remove(index);
            self.grid.push(vec![blank; self.cols]);
        }
    }

    fn delete_chars(&mut self, count: usize) {
        let blank = self.blank_cell();
        let col = self.cursor_col.min(self.cols.saturating_sub(1));
        let row = &mut self.grid[self.cursor_row];
        let count = count.min(self.cols - col);
        for _ in 0..count {
            row.remove(col);
            row.push(blank);
        }
    }

    fn insert_chars(&mut self, count: usize) {
        let blank = self.blank_cell();
        let col = self.cursor_col.min(self.cols.saturating_sub(1));
        let row = &mut self.grid[self.cursor_row];
        let count = count.min(self.cols - col);
        for _ in 0..count {
            row.insert(col, blank);
            row.pop();
        }
    }

    fn erase_chars(&mut self, count: usize) {
        let blank = self.blank_cell();
        let col = self.cursor_col.min(self.cols.saturating_sub(1));
        let row = &mut self.grid[self.cursor_row];
        for cell in row.iter_mut().skip(col).take(count) {
            *cell = blank;
        }
    }

    fn save_cursor(&mut self) {
        self.saved_cursor = (self.cursor_row, self.cursor_col);
    }

    fn restore_cursor(&mut self) {
        self.cursor_row = self.saved_cursor.0.min(self.rows - 1);
        self.cursor_col = self.saved_cursor.1.min(self.cols);
        self.wrap_pending = false;
    }
}

fn row_to_string(row: &[Cell]) -> String {
    let mut text = String::with_capacity(row.len());
    for cell in row {
        if cell.ch != '\0' {
            text.push(cell.ch);
        }
    }
    text.trim_end_matches(' ').to_string()
}

fn sanitize_rows(grid: &mut [Vec<Cell>], cols: usize) {
    for row in grid {
        if cols == 0 {
            continue;
        }
        for (col, slot) in row.iter_mut().enumerate().take(cols) {
            let cell = *slot;
            if cell.ch == '\0' && col == 0 {
                *slot = Cell::blank();
                continue;
            }
            if cell.ch != '\0' && cell.ch.width().unwrap_or(0) > 1 && col + 1 >= cols {
                *slot = Cell::blank();
            }
        }
    }
}

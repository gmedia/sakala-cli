//! Where everything the user sees goes through.
//!
//! Results go to stdout; notes, prompts, and errors go to stderr. Text for
//! people is always cleaned ([`crate::text`]) and token-redacted here, so a
//! command cannot forget it. Color is added after cleaning.

use std::cell::RefCell;
use std::io::Write;
use std::rc::Rc;

use anstyle::{AnsiColor, Style};
use comfy_table::{Table, presets};
use serde_json::Value;

use crate::error::{CliError, Result, code};
use crate::{text, token};

/// A slug, at most 63 characters, has to fit whole: people copy it.
const CELL_MAX: usize = 63;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Plain,
    Heading,
    Good,
    Warning,
    Bad,
    Dim,
}

impl Tone {
    fn style(self) -> Style {
        match self {
            Self::Plain => Style::new(),
            Self::Heading => Style::new().bold(),
            Self::Good => AnsiColor::Green.on_default(),
            Self::Warning => AnsiColor::Yellow.on_default(),
            Self::Bad => AnsiColor::Red.on_default(),
            Self::Dim => Style::new().dimmed(),
        }
    }
}

/// Stderr, shared with the API client, which has something to say while a
/// command waits for it.
#[derive(Clone)]
pub struct Notes<'a> {
    err: Rc<RefCell<&'a mut dyn Write>>,
    /// `--quiet` or `--json`.
    silent: bool,
    color: bool,
}

impl<'a> Notes<'a> {
    pub fn new(err: &'a mut dyn Write, silent: bool, color: bool) -> Self {
        Self {
            err: Rc::new(RefCell::new(err)),
            silent,
            color,
        }
    }

    /// One line about the result; nothing when silent.
    pub fn note(&self, tone: Tone, raw: &str) -> Result<()> {
        if self.silent {
            return Ok(());
        }
        self.write(tone, &human(raw))
    }

    fn write(&self, tone: Tone, cleaned: &str) -> Result<()> {
        let line = paint(tone, cleaned, self.color);
        writeln!(self.err.borrow_mut(), "{line}")?;
        Ok(())
    }
}

pub struct Ui<'a> {
    pub out: &'a mut dyn Write,
    pub notes: Notes<'a>,
    pub json: bool,
    pub quiet: bool,
    pub color_out: bool,
}

fn paint(tone: Tone, cleaned: &str, color: bool) -> String {
    let style = tone.style();
    if color && !cleaned.is_empty() {
        format!("{style}{cleaned}{style:#}")
    } else {
        cleaned.to_owned()
    }
}

/// Clean first, redact second: removing control characters must not be able to
/// join a token back together.
fn human(raw: &str) -> String {
    token::redact(&text::line(raw)).into_owned()
}

impl Ui<'_> {
    /// One line of the result, on stdout.
    pub fn line(&mut self, tone: Tone, raw: &str) -> Result<()> {
        writeln!(self.out, "{}", paint(tone, &human(raw), self.color_out))?;
        Ok(())
    }

    /// One line about the result, on stderr; silent with `--quiet` or `--json`.
    pub fn note(&mut self, tone: Tone, raw: &str) -> Result<()> {
        self.notes.note(tone, raw)
    }

    /// A warning the user has to see even with `--quiet`; on stderr.
    pub fn warn(&mut self, raw: &str) -> Result<()> {
        let text = format!("Peringatan: {}", human(raw));
        self.notes.write(Tone::Warning, &text)
    }

    /// A question, on stderr, with the cursor left on the same line.
    pub fn ask(&mut self, raw: &str) -> Result<()> {
        let mut err = self.notes.err.borrow_mut();
        write!(err, "{} ", human(raw))?;
        Ok(err.flush()?)
    }

    pub fn table(&mut self, headers: &[&str], rows: &[Vec<String>]) -> Result<()> {
        let mut table = Table::new();
        table.load_style(presets::NOTHING);
        table.set_header(headers.to_vec());
        for row in rows {
            table.add_row(
                row.iter()
                    .map(|cell| text::cell(&human(cell), CELL_MAX))
                    .collect::<Vec<_>>(),
            );
        }
        for column in table.column_iter_mut() {
            column.set_padding((0, 2));
        }
        for (index, line) in table.lines().enumerate() {
            let tone = if index == 0 {
                Tone::Heading
            } else {
                Tone::Plain
            };
            writeln!(self.out, "{}", paint(tone, line.trim_end(), self.color_out))?;
        }
        Ok(())
    }

    /// `label  value` pairs, aligned.
    pub fn fields(&mut self, fields: &[(&str, String)]) -> Result<()> {
        let width = fields
            .iter()
            .map(|(label, _)| label.chars().count())
            .max()
            .unwrap_or_default();
        for (label, value) in fields {
            self.line(Tone::Plain, &format!("{label:<width$}  {value}"))?;
        }
        Ok(())
    }

    /// API data, unchanged, as indented JSON on stdout.
    pub fn json(&mut self, value: &Value) -> Result<()> {
        let json = serde_json::to_string_pretty(value).expect("a JSON value always serializes");
        writeln!(self.out, "{}", text::json_safe(&json))?;
        Ok(())
    }

    /// One object per line, for followed logs.
    pub fn ndjson(&mut self, value: &Value) -> Result<()> {
        writeln!(self.out, "{}", text::json_safe(&value.to_string()))?;
        Ok(self.out.flush()?)
    }

    pub fn error(&mut self, error: &CliError) -> Result<()> {
        if self.json {
            let json = token::redact(&error.to_json().to_string()).into_owned();
            return self.notes.write(Tone::Plain, &text::json_safe(&json));
        }
        let message = human(&error.message);
        if error.has_code(code::CANCELLED) {
            // The user said no, and got what they asked for.
            self.notes.write(Tone::Plain, &message)?;
        } else {
            self.notes.write(Tone::Bad, &format!("Gagal: {message}"))?;
        }
        for hint in &error.hints {
            self.notes.write(Tone::Plain, &human(hint))?;
        }
        Ok(())
    }
}

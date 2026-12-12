use std::io::{self, Write};
use std::process::{Command, Stdio};

use anyhow::{Result, bail};
use serde::Serialize;
use serde_json::ser::{Formatter, PrettyFormatter, Serializer};
use unicode_general_category::{GeneralCategory, get_general_category};

pub fn json(value: &impl Serialize) -> Result<String> {
    let mut bytes = Vec::new();
    value.serialize(&mut Serializer::with_formatter(
        &mut bytes,
        JsonFormatter::default(),
    ))?;
    Ok(String::from_utf8(bytes)?
        .replace('&', "\\u0026")
        .replace('<', "\\u003c")
        .replace('>', "\\u003e")
        .replace('\u{2028}', "\\u2028")
        .replace('\u{2029}', "\\u2029"))
}

// Match the existing JSON representation for floats that have integer values.
#[derive(Default)]
struct JsonFormatter<'a>(PrettyFormatter<'a>);

impl Formatter for JsonFormatter<'_> {
    fn write_f64<W: ?Sized + Write>(&mut self, writer: &mut W, value: f64) -> io::Result<()> {
        if value.abs() >= 1e21 {
            writer.write_all(format!("{value:e}").replace('e', "e+").as_bytes())
        } else if value != 0.0 && value.abs() < 1e-6 {
            write!(writer, "{value:e}")
        } else {
            write!(writer, "{value}")
        }
    }

    fn begin_array<W: ?Sized + Write>(&mut self, writer: &mut W) -> io::Result<()> {
        self.0.begin_array(writer)
    }
    fn end_array<W: ?Sized + Write>(&mut self, writer: &mut W) -> io::Result<()> {
        self.0.end_array(writer)
    }
    fn begin_array_value<W: ?Sized + Write>(
        &mut self,
        writer: &mut W,
        first: bool,
    ) -> io::Result<()> {
        self.0.begin_array_value(writer, first)
    }
    fn end_array_value<W: ?Sized + Write>(&mut self, writer: &mut W) -> io::Result<()> {
        self.0.end_array_value(writer)
    }
    fn begin_object<W: ?Sized + Write>(&mut self, writer: &mut W) -> io::Result<()> {
        self.0.begin_object(writer)
    }
    fn end_object<W: ?Sized + Write>(&mut self, writer: &mut W) -> io::Result<()> {
        self.0.end_object(writer)
    }
    fn begin_object_key<W: ?Sized + Write>(
        &mut self,
        writer: &mut W,
        first: bool,
    ) -> io::Result<()> {
        self.0.begin_object_key(writer, first)
    }
    fn end_object_key<W: ?Sized + Write>(&mut self, writer: &mut W) -> io::Result<()> {
        self.0.end_object_key(writer)
    }
    fn begin_object_value<W: ?Sized + Write>(&mut self, writer: &mut W) -> io::Result<()> {
        self.0.begin_object_value(writer)
    }
    fn end_object_value<W: ?Sized + Write>(&mut self, writer: &mut W) -> io::Result<()> {
        self.0.end_object_value(writer)
    }
}

pub fn delimited(
    headers: Option<&[&str]>,
    rows: &[Vec<String>],
    format: super::Format,
    quote_empty: bool,
) -> String {
    let separator = if format == super::Format::Tsv {
        "\t"
    } else {
        ","
    };
    let line = |cells: &[&str]| {
        cells
            .iter()
            .map(|cell| {
                if *cell == "\\."
                    || cell.contains(['\r', '\n', '"'])
                    || cell.contains(separator)
                    || cell.starts_with(char::is_whitespace)
                    || (quote_empty && cells.len() == 1 && cell.is_empty())
                {
                    format!("\"{}\"", cell.replace('"', "\"\""))
                } else {
                    (*cell).to_owned()
                }
            })
            .collect::<Vec<_>>()
            .join(separator)
    };
    headers
        .into_iter()
        .map(line)
        .chain(
            rows.iter()
                .map(|row| line(&row.iter().map(String::as_str).collect::<Vec<_>>())),
        )
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn spreadsheet_text(format: super::Format, value: &str) -> String {
    if matches!(format, super::Format::Csv | super::Format::Tsv)
        && value
            .trim_start()
            .starts_with(['=', '+', '-', '@', '＝', '＋', '－', '＠'])
    {
        return format!("'{value}");
    }
    value.into()
}

pub fn terminal_text(value: &str) -> String {
    use std::fmt::Write;
    let mut text = String::new();
    for ch in value.chars() {
        match ch {
            '\x07' => text.push_str("\\a"),
            '\x08' => text.push_str("\\b"),
            '\t' => text.push_str("\\t"),
            '\n' => text.push_str("\\n"),
            '\x0b' => text.push_str("\\v"),
            '\x0c' => text.push_str("\\f"),
            '\r' => text.push_str("\\r"),
            ch if ch.is_ascii_control() => write!(text, "\\x{:02x}", ch as u32).unwrap(),
            ch if ch.is_control()
                || matches!(ch, '\u{061c}' | '\u{200e}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}') =>
            {
                write!(text, "\\u{:04x}", ch as u32).unwrap();
            }
            ch => text.push(ch),
        }
    }
    text
}

fn clip_width(value: &str, width: usize) -> &str {
    let mut used = 0;
    for (index, ch) in value.char_indices() {
        used += rune_width(ch);
        if used > width {
            return &value[..index];
        }
    }
    value
}

pub fn table(
    headers: &[&str],
    rows: &[Vec<String>],
    alternatives: &[Vec<&str>],
    max_width: usize,
    truncate: bool,
) -> String {
    if headers.is_empty() {
        return String::new();
    }
    let measure = |row: &[&str], widths: &mut [usize]| {
        row.iter()
            .zip(widths)
            .map(|(cell, width)| {
                let lines = cell
                    .replace("\r\n", "\n")
                    .replace('\r', "\n")
                    .split('\n')
                    .map(terminal_text)
                    .collect::<Vec<_>>();
                *width = (*width).max(
                    lines
                        .iter()
                        .map(|line| display_width(line))
                        .max()
                        .unwrap_or(0),
                );
                lines
            })
            .collect::<Vec<_>>()
    };
    let mut widths = vec![0; headers.len()];
    let body = rows
        .iter()
        .map(|row| {
            measure(
                &row.iter().map(String::as_str).collect::<Vec<_>>(),
                &mut widths,
            )
        })
        .collect::<Vec<_>>();
    let body_widths = widths.clone();
    let mut header = measure(headers, &mut widths);
    let table_width = |widths: &[usize]| 1 + widths.iter().map(|width| width + 3).sum::<usize>();
    if max_width > 0 {
        for alternative in alternatives {
            if table_width(&widths) <= max_width {
                break;
            }
            let mut candidate_widths = body_widths.clone();
            let candidate = measure(alternative, &mut candidate_widths);
            if table_width(&candidate_widths) < table_width(&widths)
                || (truncate && table_width(&candidate_widths) == table_width(&widths))
            {
                header = candidate;
                widths = candidate_widths;
            }
        }
        if truncate {
            let excess = table_width(&widths).saturating_sub(max_width);
            if excess > 0 {
                widths[0] = widths[0].saturating_sub(excess).max(1);
            }
        }
    }
    let border = |left: &str, middle: &str, right: &str| {
        format!(
            "{left}{}{right}",
            widths
                .iter()
                .map(|width| "─".repeat(width + 2))
                .collect::<Vec<_>>()
                .join(middle)
        )
    };
    let mut lines = vec![border("┌", "┬", "┐")];
    for (index, row) in std::iter::once(&header).chain(&body).enumerate() {
        for line in 0..row.iter().map(Vec::len).max().unwrap_or(1) {
            let columns = row
                .iter()
                .zip(&widths)
                .map(|(column, &width)| {
                    let value = column.get(line).map_or("", String::as_str);
                    let clipped = display_width(value) > width;
                    let label = if clipped {
                        clip_width(value, width.saturating_sub(1))
                    } else {
                        value
                    };
                    let ellipsis = if clipped { "…" } else { "" };
                    format!(
                        " {label}{ellipsis}{} ",
                        " ".repeat(width - display_width(label) - usize::from(clipped))
                    )
                })
                .collect::<Vec<_>>()
                .join("│");
            lines.push(format!("│{columns}│"));
        }
        if index == 0 {
            lines.push(border("├", "┼", "┤"));
        }
    }
    lines.push(border("└", "┴", "┘"));
    lines.join("\n")
}

impl super::App<'_> {
    pub fn validate_watch(&self, watch: bool, format: super::Format) -> Result<()> {
        if watch && format != super::Format::Table {
            return Err(super::usage("--watch requires table format"));
        }
        if watch && !self.interactive_output {
            return Err(super::usage("--watch requires a terminal on stdout"));
        }
        Ok(())
    }

    pub fn write_table(
        &mut self,
        headers: &[&str],
        rows: &[Vec<String>],
        alternatives: &[Vec<&str>],
        watch: bool,
        truncate: bool,
        copy: bool,
    ) -> Result<()> {
        use crossterm::terminal;
        let mut width = 0;
        if watch {
            width = watch_table(self.output, |width| {
                table(headers, rows, alternatives, width, truncate)
            })?;
        } else if self.interactive_output
            && let Ok((columns, _)) = terminal::size()
        {
            width = columns.into();
        }
        let text = table(headers, rows, alternatives, width, truncate && !watch);
        self.emit(&text)?;
        if copy {
            self.output.flush()?;
            clipboard(&table(headers, rows, alternatives, width, false))?;
        }
        Ok(())
    }
}

fn watch_table(output: &mut dyn Write, render: impl Fn(usize) -> String) -> Result<usize> {
    use crossterm::{cursor, execute, terminal};
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };
    use std::{thread, time::Duration};

    let (mut width, mut height) = terminal::size()?;
    if width == 0 || height == 0 {
        bail!("--watch requires a positive terminal width and height");
    }
    let stopped = Arc::new(AtomicBool::new(false));
    let interrupt = Arc::clone(&stopped);
    ctrlc::set_handler(move || interrupt.store(true, Ordering::Relaxed))?;
    execute!(&mut &mut *output, terminal::EnterAlternateScreen)?;
    let result: Result<()> = (|| {
        let mut text = render(width.into());
        loop {
            execute!(
                &mut &mut *output,
                terminal::Clear(terminal::ClearType::All),
                cursor::MoveTo(0, 0)
            )?;
            let frame = text
                .lines()
                .take(height.into())
                .map(|line| clip_width(line, width.into()))
                .collect::<Vec<_>>();
            write!(output, "{}", frame.join("\r\n"))?;
            output.flush()?;
            loop {
                thread::sleep(Duration::from_millis(100));
                if stopped.load(Ordering::Relaxed) {
                    return Ok(());
                }
                let (cols, lines) = terminal::size()?;
                if cols != 0 && lines != 0 && (cols, lines) != (width, height) {
                    if cols != width {
                        text = render(cols.into());
                    }
                    (width, height) = (cols, lines);
                    break;
                }
            }
        }
    })();
    let restored = execute!(&mut &mut *output, terminal::LeaveAlternateScreen);
    result?;
    restored?;
    Ok(width.into())
}

fn display_width(value: &str) -> usize {
    value.chars().map(rune_width).sum()
}

fn rune_width(character: char) -> usize {
    if matches!(
        get_general_category(character),
        GeneralCategory::NonspacingMark
            | GeneralCategory::SpacingMark
            | GeneralCategory::EnclosingMark
    ) {
        0
    } else if matches!(character as u32,
        0x1100..=0x115f | 0x2329..=0x232a | 0x2e80..=0xa4cf | 0xac00..=0xd7a3 |
        0xf900..=0xfaff | 0xfe10..=0xfe6f | 0xff00..=0xff60 | 0x1f300..=0x1faff | 0x20000..=0x3fffd
    ) {
        2
    } else {
        1
    }
}

pub fn clipboard(text: &str) -> Result<()> {
    let commands: &[(&str, &[&str])] = match std::env::consts::OS {
        "macos" => &[("pbcopy", &[])],
        "windows" => &[
            ("clip", &[]),
            (
                "powershell.exe",
                &["-NoProfile", "-Command", "Set-Clipboard"],
            ),
            ("powershell", &["-NoProfile", "-Command", "Set-Clipboard"]),
        ],
        "linux" => &[
            ("wl-copy", &[]),
            ("xclip", &["-selection", "clipboard"]),
            ("xsel", &["--clipboard", "--input"]),
        ],
        _ => &[],
    };
    write_clipboard(text, commands)
}

fn write_clipboard(text: &str, commands: &[(&str, &[&str])]) -> Result<()> {
    for &(program, args) in commands {
        let Ok(mut child) = Command::new(program)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        else {
            continue;
        };
        let written = child.stdin.take().unwrap().write_all(text.as_bytes());
        let status = child.wait();
        if written.is_ok() && status.is_ok_and(|status| status.success()) {
            return Ok(());
        }
    }
    bail!("Could not copy output to the clipboard.")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn clipboard_falls_back_and_sends_text_without_a_trailing_newline() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("result");
        let output = path.to_str().unwrap();
        let commands: &[(&str, &[&str])] = &[
            ("toggl-test-clipboard-does-not-exist", &[]),
            ("sh", &["-c", "cat >/dev/null; exit 1"]),
            ("sh", &["-c", "cat > \"$1\"", "clipboard", output]),
        ];
        write_clipboard("first\nsecond", commands).unwrap();
        assert_eq!(std::fs::read_to_string(path).unwrap(), "first\nsecond");
        assert_eq!(
            write_clipboard("unused", &[]).unwrap_err().to_string(),
            "Could not copy output to the clipboard."
        );
    }

    #[test]
    fn text_exports_protect_formulas_and_terminal_control_characters() {
        use super::super::Format;
        assert_eq!(spreadsheet_text(Format::Tsv, " ＝total"), "' ＝total");
        assert_eq!(spreadsheet_text(Format::Json, "=total"), "=total");
        assert_eq!(terminal_text("one\x1b\u{202e}two"), "one\\x1b\\u202etwo");
        assert_eq!(
            delimited(Some(&["desc"]), &[vec![String::new()]], Format::Csv, true),
            "desc\n\"\""
        );
        let rows = [vec!["Long project name".into(), "1".into()]];
        let rendered = table(
            &["Project", "2026-12-01"],
            &rows,
            &[vec!["Proj.", "01"]],
            14,
            true,
        );
        assert!(rendered.contains('…') && rendered.contains("01"));
        assert!(rendered.lines().all(|line| display_width(line) <= 14));
    }

    #[test]
    fn table_aligns_wide_combining_and_multiline_cells() {
        let text = table(
            &["A", "B"],
            &[vec!["猫\r\nA\u{0301}".into(), "😀".into()]],
            &[],
            0,
            false,
        );
        assert_eq!(
            text,
            "┌────┬────┐\n│ A  │ B  │\n├────┼────┤\n│ 猫 │ 😀 │\n│ A\u{0301}  │    │\n└────┴────┘"
        );
    }
}

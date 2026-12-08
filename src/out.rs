//! Terminal output shaped like Laravel's console components (info/warn/error
//! lines, two-column details, tasks), so `obsidian-notes` prints what
//! the PHP version printed. Colours only on a terminal, and never with NO_COLOR.

use std::io::IsTerminal;

pub struct Out {
    color: bool,
    width: usize,
}

const RESET: &str = "\x1b[0m";

impl Out {
    pub fn new() -> Self {
        let color = std::io::stdout().is_terminal()
            && std::env::var_os("NO_COLOR").is_none_or(|v| v.is_empty())
            && enable_ansi();
        let width = std::env::var("COLUMNS")
            .ok()
            .and_then(|c| c.parse().ok())
            .or_else(|| terminal_size::terminal_size().map(|(w, _)| w.0 as usize))
            .unwrap_or(80);
        Self { color, width }
    }

    fn paint(&self, code: &str, s: &str) -> String {
        if self.color {
            format!("\x1b[{code}m{s}{RESET}")
        } else {
            s.to_string()
        }
    }

    /// Render `<comment>...</comment>` highlights (yellow).
    fn markup(&self, s: &str) -> String {
        let (open, close) = if self.color {
            ("\x1b[33m", RESET)
        } else {
            ("", "")
        };
        s.replace("<comment>", open).replace("</comment>", close)
    }

    fn line(&self, label: &str, code: &str, message: &str) {
        let mut message = message.to_string();
        if !message.ends_with(['.', '?', '!', ':']) {
            message.push('.');
        }
        println!(
            "\n  {} {}\n",
            self.paint(code, &format!(" {label} ")),
            self.markup(&message)
        );
    }

    pub fn info(&self, message: &str) {
        self.line("INFO", "44;37", message);
    }

    pub fn warn(&self, message: &str) {
        self.line("WARN", "43;30", message);
    }

    pub fn error(&self, message: &str) {
        self.line("ERROR", "41;37", message);
    }

    pub fn two_column(&self, first: &str, second: &str) {
        println!("{}", self.two_column_line(first, second));
    }

    fn two_column_line(&self, first: &str, second: &str) -> String {
        // Laravel drops one trailing punctuation mark from the first column.
        let first = first.strip_suffix(['.', '?', '!', ':']).unwrap_or(first);
        let room = self.width.min(150).saturating_sub(4);
        if second.is_empty() {
            let dots = room.saturating_sub(len(first) + 1);
            return format!("  {first} {}", self.paint("90", &".".repeat(dots.max(1))));
        }
        let dots = room.saturating_sub(len(first) + len(second) + 2);
        format!(
            "  {first} {} {second}",
            self.paint("90", &".".repeat(dots.max(1)))
        )
    }

    /// Run a step, then print `  description ...... 12ms DONE` (or FAIL).
    pub fn task<T, E>(&self, description: &str, f: impl FnOnce() -> Result<T, E>) -> Result<T, E> {
        let start = std::time::Instant::now();
        let result = f();
        let ms = start.elapsed().as_millis();
        let status = if result.is_ok() {
            self.paint("1;32", "DONE")
        } else {
            self.paint("1;31", "FAIL")
        };
        let time = format!("{ms}ms");
        let room = self.width.min(150).saturating_sub(4);
        let dots = room.saturating_sub(len(description) + time.len() + 4 + 3);
        println!(
            "  {description} {} {} {status}",
            self.paint("90", &".".repeat(dots.max(1))),
            self.paint("90", &time)
        );
        result
    }
}

fn len(s: &str) -> usize {
    s.chars().count()
}

/// Colours need virtual-terminal processing on the Windows console.
#[cfg(windows)]
fn enable_ansi() -> bool {
    use windows_sys::Win32::System::Console::{
        ENABLE_VIRTUAL_TERMINAL_PROCESSING, GetConsoleMode, GetStdHandle, STD_OUTPUT_HANDLE,
        SetConsoleMode,
    };
    // SAFETY: plain console API calls on this process's own stdout handle.
    unsafe {
        let handle = GetStdHandle(STD_OUTPUT_HANDLE);
        let mut mode = 0;
        GetConsoleMode(handle, &mut mode) != 0
            && SetConsoleMode(handle, mode | ENABLE_VIRTUAL_TERMINAL_PROCESSING) != 0
    }
}

#[cfg(not(windows))]
fn enable_ansi() -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_column_fills_the_width_with_dots() {
        let out = Out {
            color: false,
            width: 40,
        };
        let line = out.two_column_line("Package", "vendor/pkg");
        assert_eq!(line, format!("  Package {} vendor/pkg", ".".repeat(17)));
        assert_eq!(line.len(), 38);
    }
}

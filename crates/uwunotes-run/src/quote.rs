//! Placeholders, and quoting what goes into them.
//!
//! The user writes `python {datei}`; the file is `C:\Mein Ordner\a&b.py`. The
//! command that runs has to hand Python exactly that path as one argument, and
//! it must not start a second command at the `&`. Every value is quoted for the
//! shell it is going to, which is why the user writes `{datei}` and not
//! `"{datei}"`.
//!
//! Only the five names below are placeholders. Anything else in braces stays as
//! it is, so a PowerShell `{ $_.Name }` or a shell `${HOME}` survives.

use std::fmt;
use std::path::Path;

use serde::Deserialize;

/// Which shell runs the line. On macOS and Linux it is always `sh`; the page
/// only offers a choice on Windows, and [`Shell::effective`] enforces that.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Shell {
    Sh,
    Cmd,
    PowerShell,
}

impl Shell {
    /// The shell that will really run: `sh` everywhere but Windows, whatever
    /// was asked for, so the quoting always matches the interpreter.
    pub fn effective(self) -> Shell {
        if cfg!(windows) {
            if self == Shell::Sh {
                Shell::Cmd
            } else {
                self
            }
        } else {
            Shell::Sh
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QuoteError {
    /// A placeholder that needs a saved file, in a document that has none.
    NoFile(&'static str),
    /// `cmd` ends a command at a line break, and no quoting changes that.
    LineBreakForCmd(&'static str),
    /// No shell can take a NUL byte in an argument.
    Nul(&'static str),
}

impl fmt::Display for QuoteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            QuoteError::NoFile(name) => write!(f, "{{{name}}} needs a saved file"),
            QuoteError::LineBreakForCmd(name) => {
                write!(f, "{{{name}}} contains a line break, which cmd cannot take")
            }
            QuoteError::Nul(name) => write!(f, "{{{name}}} contains a NUL character"),
        }
    }
}

impl std::error::Error for QuoteError {}

/// What the placeholders are filled from.
#[derive(Debug, Clone, Copy, Default)]
pub struct Placeholders<'a> {
    /// The file on disk; `None` for a buffer that was never saved.
    pub file: Option<&'a Path>,
    /// The selected text, empty when nothing is selected.
    pub selection: &'a str,
}

const NAMES: [&str; 5] = ["datei", "ordner", "name", "ext", "auswahl"];

impl Placeholders<'_> {
    fn value(&self, name: &'static str) -> Result<String, QuoteError> {
        if name == "auswahl" {
            return Ok(self.selection.to_owned());
        }
        let file = self.file.ok_or(QuoteError::NoFile(name))?;
        let text = |part: Option<&std::ffi::OsStr>| {
            part.map(|part| part.to_string_lossy().into_owned())
                .unwrap_or_default()
        };
        Ok(match name {
            "datei" => file.to_string_lossy().into_owned(),
            "ordner" => text(file.parent().map(Path::as_os_str)),
            "name" => text(file.file_stem()),
            _ => text(file.extension()),
        })
    }
}

/// Replaces the placeholders in `template`, each value quoted for `shell`.
pub fn expand(
    template: &str,
    shell: Shell,
    values: &Placeholders<'_>,
) -> Result<String, QuoteError> {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        let hit = NAMES
            .iter()
            .find(|name| after.starts_with(*name) && after[name.len()..].starts_with('}'));
        match hit {
            Some(name) => {
                out.push_str(&quote_named(shell, &values.value(name)?, name)?);
                rest = &after[name.len() + 1..];
            }
            None => {
                out.push('{');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    Ok(out)
}

/// `value` as one literal word for `shell`.
pub fn quote(shell: Shell, value: &str) -> Result<String, QuoteError> {
    quote_named(shell, value, "auswahl")
}

fn quote_named(shell: Shell, value: &str, name: &'static str) -> Result<String, QuoteError> {
    if value.contains('\0') {
        return Err(QuoteError::Nul(name));
    }
    Ok(match shell {
        // Inside single quotes nothing is special; a quote itself closes,
        // is escaped, and reopens.
        Shell::Sh => format!("'{}'", value.replace('\'', r"'\''")),
        // Same idea, doubled instead of escaped. PowerShell also takes the
        // typographic single quotes as quotes, so those are doubled too.
        Shell::PowerShell => {
            let mut out = String::with_capacity(value.len() + 2);
            out.push('\'');
            for c in value.chars() {
                if matches!(c, '\'' | '\u{2018}' | '\u{2019}' | '\u{201A}' | '\u{201B}') {
                    out.push(c);
                }
                out.push(c);
            }
            out.push('\'');
            out
        }
        Shell::Cmd => quote_cmd(value, name)?,
    })
}

/// `cmd` has no quoting that turns everything off. This is what the standard
/// library does for arguments to batch files (the BatBadBut fix): double
/// quotes keep `&|<>^` literal, a quote inside is doubled (which `cmd` reads
/// as leaving and re-entering the quotes, and programs read as one `"`), `%`
/// becomes `%%cd:~,%` so `%PATH%` is not expanded, and backslashes before a
/// quote are doubled so a program does not read `\"` as an escaped quote.
fn quote_cmd(value: &str, name: &'static str) -> Result<String, QuoteError> {
    if value.contains(['\r', '\n']) {
        return Err(QuoteError::LineBreakForCmd(name));
    }
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    let mut backslashes = 0;
    for c in value.chars() {
        match c {
            '\\' => {
                backslashes += 1;
                out.push('\\');
                continue;
            }
            '"' => {
                out.extend(std::iter::repeat_n('\\', backslashes));
                out.push_str("\"\"");
            }
            '%' => out.push_str("%%cd:~,%"),
            _ => out.push(c),
        }
        backslashes = 0;
    }
    out.extend(std::iter::repeat_n('\\', backslashes));
    out.push('"');
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sh_quotes_everything_into_one_word() {
        assert_eq!(quote(Shell::Sh, "a b").unwrap(), "'a b'");
        assert_eq!(quote(Shell::Sh, "").unwrap(), "''");
        assert_eq!(quote(Shell::Sh, "it's").unwrap(), r"'it'\''s'");
        assert_eq!(
            quote(Shell::Sh, "$(rm -rf ~)`x`;|&").unwrap(),
            "'$(rm -rf ~)`x`;|&'"
        );
        assert_eq!(quote(Shell::Sh, "a\nb").unwrap(), "'a\nb'");
    }

    #[test]
    fn powershell_doubles_every_kind_of_single_quote() {
        assert_eq!(quote(Shell::PowerShell, "a b").unwrap(), "'a b'");
        assert_eq!(quote(Shell::PowerShell, "it's").unwrap(), "'it''s'");
        assert_eq!(
            quote(Shell::PowerShell, "\u{2019}; x").unwrap(),
            "'\u{2019}\u{2019}; x'"
        );
        assert_eq!(
            quote(Shell::PowerShell, "$env:PATH; $(x)").unwrap(),
            "'$env:PATH; $(x)'"
        );
    }

    #[test]
    fn cmd_keeps_metacharacters_and_variables_literal() {
        assert_eq!(
            quote(Shell::Cmd, r"C:\Mein Ordner\a&b.txt").unwrap(),
            r#""C:\Mein Ordner\a&b.txt""#
        );
        assert_eq!(
            quote(Shell::Cmd, "%PATH%").unwrap(),
            r#""%%cd:~,%PATH%%cd:~,%""#
        );
        assert_eq!(quote(Shell::Cmd, r#"say "hi""#).unwrap(), r#""say ""hi""""#);
        assert_eq!(quote(Shell::Cmd, r"C:\").unwrap(), r#""C:\\""#);
        assert_eq!(quote(Shell::Cmd, r#"a\"b"#).unwrap(), r#""a\\""b""#);
        assert_eq!(quote(Shell::Cmd, "a|b<c>d^e").unwrap(), r#""a|b<c>d^e""#);
    }

    #[test]
    fn cmd_refuses_line_breaks_and_everyone_refuses_nul() {
        assert_eq!(
            quote(Shell::Cmd, "a\nb"),
            Err(QuoteError::LineBreakForCmd("auswahl"))
        );
        assert_eq!(quote(Shell::Sh, "a\0b"), Err(QuoteError::Nul("auswahl")));
    }

    #[test]
    fn expands_the_five_names_and_nothing_else() {
        let file = Path::new("/home/u/Mein Ordner/notiz.tar.gz");
        let values = Placeholders {
            file: Some(file),
            selection: "x y",
        };
        let line = expand(
            "cd {ordner} && run {datei} {name}.{ext} {auswahl} {unbekannt} ${HOME} { $_ }",
            Shell::Sh,
            &values,
        )
        .unwrap();
        assert_eq!(
            line,
            "cd '/home/u/Mein Ordner' && run '/home/u/Mein Ordner/notiz.tar.gz' 'notiz.tar'.'gz' 'x y' {unbekannt} ${HOME} { $_ }"
        );
    }

    #[test]
    fn a_file_placeholder_without_a_file_is_an_error() {
        let values = Placeholders {
            file: None,
            selection: "",
        };
        assert_eq!(
            expand("echo {auswahl}", Shell::Sh, &values).unwrap(),
            "echo ''"
        );
        assert_eq!(
            expand("cat {datei}", Shell::Sh, &values),
            Err(QuoteError::NoFile("datei"))
        );
    }

    #[test]
    fn a_file_without_extension_has_an_empty_ext() {
        let values = Placeholders {
            file: Some(Path::new("/a/Makefile")),
            selection: "",
        };
        assert_eq!(
            expand("{name}|{ext}", Shell::Sh, &values).unwrap(),
            "'Makefile'|''"
        );
    }
}

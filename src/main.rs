// SPDX-License-Identifier: GPL-3.0-only

//! rex, a terminal.
//!
//! - `app.rs`: the window with its tabs, and what the shortcuts do
//! - `splits.rs`: how the parts of a tab are arranged
//! - `share/rusty-desktop/apps/rex.toml`: all settings and their defaults
//! - the folder `ui`: what all Rusty apps share. The terminal itself is in
//!   `ui/src/terminal.rs`.

mod app;
mod splits;

use std::path::PathBuf;

use anyhow::Result;
use rusty_ui::{
    app_settings,
    window::{self, Options},
};

const DESCRIPTION: &str = include_str!("../share/rusty-desktop/apps/rex.toml");

const HELP: &str = "rex, a fast terminal with tabs and splits

Usage: rex [options] [-e command arguments...]

  -d, --folder <folder>   start in this folder
  -e, --command ...       run this instead of the shell (has to be the last option)
  -t, --title <title>     the name of the first tab
      --settings          open the settings
  -h, --help              show this
  -V, --version           show the version

The settings are in ~/.config/rex/config.toml. Ctrl+comma opens them.";

/// What was written after \"rex\" when it was started.
#[derive(Debug, Default, PartialEq)]
pub struct Arguments {
    pub folder: Option<PathBuf>,
    pub command: Option<(String, Vec<String>)>,
    pub title: Option<String>,
    pub settings: bool,
}

fn main() {
    let arguments = match read(std::env::args().skip(1)) {
        Ok(Some(arguments)) => arguments,
        Ok(None) => return,
        Err(problem) => {
            eprintln!("{problem}\nTry `rex --help`.");
            std::process::exit(2);
        }
    };
    if let Err(err) = start(arguments) {
        eprintln!("rex couldn't start: {err:#}");
        std::process::exit(1);
    }
}

fn start(arguments: Arguments) -> Result<()> {
    let description = app_settings::read(DESCRIPTION)?;
    let options = Options {
        id: "rex",
        title: "rex".into(),
        size: (900, 580),
        smallest: (240, 120),
    };
    window::run(options, |win| app::Rex::new(description, arguments, win))
}

/// `None` if everything is said already.
fn read(mut arguments: impl Iterator<Item = String>) -> Result<Option<Arguments>, String> {
    let mut result = Arguments::default();
    while let Some(argument) = arguments.next() {
        let mut value = || {
            let missing = || format!("Something is missing after {argument}.");
            arguments.next().ok_or_else(missing)
        };
        match argument.as_str() {
            "-h" | "--help" => {
                println!("{HELP}");
                return Ok(None);
            }
            "-V" | "--version" => {
                println!("rex {}", env!("CARGO_PKG_VERSION"));
                return Ok(None);
            }
            "-d" | "--folder" | "--working-directory" => result.folder = Some(value()?.into()),
            "-t" | "--title" => result.title = Some(value()?),
            "--settings" => result.settings = true,
            "-e" | "--command" | "--" => {
                let program = value()?;
                result.command = Some((program, arguments.by_ref().collect()));
            }
            // `rex /some/folder` and `rex htop` do what one would expect.
            other if !other.starts_with('-') => {
                if std::path::Path::new(other).is_dir() {
                    result.folder = Some(other.into());
                } else {
                    result.command = Some((other.into(), arguments.by_ref().collect()));
                }
            }
            other => return Err(format!("rex doesn't know {other}.")),
        }
    }
    Ok(Some(result))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments() {
        let read = |text: &str| read(text.split_whitespace().map(String::from));
        let all = read("-d /tmp -e vim -u x").unwrap().unwrap();
        assert_eq!(all.folder, Some("/tmp".into()));
        let command = ("vim".to_string(), vec!["-u".to_string(), "x".into()]);
        assert_eq!(all.command, Some(command));
        assert_eq!(read("/").unwrap().unwrap().folder, Some("/".into()));
        assert_eq!(read("").unwrap(), Some(Arguments::default()));
        assert!(read("-d").is_err() && read("--what").is_err());
    }

    /// Everything the program asks for has to be described.
    #[test]
    fn the_description_knows_all_settings() {
        let description = app_settings::read(DESCRIPTION).unwrap();
        let rows: Vec<_> = (description.pages.iter())
            .flat_map(|page| &page.rows)
            .collect();
        for row in &rows {
            assert!(row.key.is_empty() || row.default.is_some(), "{}", row.key);
            assert!(row.labels.is_empty() || row.labels.len() == row.values.len());
        }
        let source = include_str!("app.rs");
        for call in [".on(\"", ".number(\"", ".text(\""] {
            for part in source.split(call).skip(1) {
                let key = part.split('"').next().unwrap();
                assert!(rows.iter().any(|row| row.key == key), "{key}");
            }
        }
        // And every shortcut does something.
        for row in rows.iter().filter(|row| row.key.starts_with("keys.")) {
            let action = format!("\"{}\"", &row.key[5..]);
            assert!(source.contains(&action), "{action}");
        }
    }
}

//! The command line, parsed: a command, its positional arguments and its `--flags`, each flag at
//! most once except the automation roots, which take one or more folders each and may repeat.

use std::ffi::OsString;

/// A usage error, in English.
#[derive(Debug)]
pub struct Usage(pub String);

/// Flags that take no value.
const SWITCHES: &[&str] = &["all", "json", "force", "dry-run", "list", "headless", "connect", "replace-older", "same-pack", "same-version", "help"];
/// Flags that take one or more values (up to the next flag) and may repeat.
const MULTI: &[&str] = &["automation-read-root", "automation-write-root"];
/// The most arguments a command line may have.
const MAX_ARGS: usize = 1024;

#[derive(Debug, Default)]
pub struct Args {
    pub command: String,
    positional: Vec<String>,
    flags: Vec<(String, Option<String>)>,
}

impl Args {
    pub fn parse(raw: &[OsString]) -> Result<Args, Usage> {
        if raw.len() > MAX_ARGS {
            return Err(Usage(format!("at most {MAX_ARGS} arguments")));
        }
        let mut words = Vec::with_capacity(raw.len());
        for w in raw {
            words.push(w.to_str().ok_or_else(|| Usage("arguments must be UTF-8 text".into()))?.to_owned());
        }
        let mut it = words.into_iter().peekable();
        let command = it.next().ok_or_else(|| Usage("no command given".into()))?;
        let mut args = Args { command, ..Args::default() };
        while let Some(word) = it.next() {
            let word = if word == "-h" { "--help".to_owned() } else { word };
            let Some(flag) = word.strip_prefix("--") else {
                args.positional.push(word);
                continue;
            };
            let (flag, inline) = match flag.split_once('=') {
                Some((f, v)) => (f.to_owned(), Some(v.to_owned())),
                None => (flag.to_owned(), None),
            };
            if SWITCHES.contains(&flag.as_str()) {
                if inline.is_some() {
                    return Err(Usage(format!("--{flag} takes no value")));
                }
                args.push(flag, None, false)?;
            } else if MULTI.contains(&flag.as_str()) {
                let mut any = false;
                if let Some(v) = inline {
                    args.push(flag.clone(), Some(v), true)?;
                    any = true;
                }
                while let Some(v) = it.next_if(|w| !w.starts_with("--") && w != "-h") {
                    args.push(flag.clone(), Some(v), true)?;
                    any = true;
                }
                if !any {
                    return Err(Usage(format!("--{flag} needs a folder")));
                }
            } else {
                let value = match inline {
                    Some(v) => v,
                    None => it.next().ok_or_else(|| Usage(format!("--{flag} needs a value")))?,
                };
                args.push(flag, Some(value), false)?;
            }
        }
        Ok(args)
    }

    fn push(&mut self, flag: String, value: Option<String>, repeats: bool) -> Result<(), Usage> {
        if !repeats && self.flags.iter().any(|(f, _)| *f == flag) {
            return Err(Usage(format!("--{flag} is given twice")));
        }
        self.flags.push((flag, value));
        Ok(())
    }

    /// Refuses flags other than `allowed`, and positional arguments beyond the first for `run`.
    pub fn only(&self, allowed: &[&str]) -> Result<(), Usage> {
        self.only_with(allowed, usize::from(self.command == "run"))
    }

    /// Refuses flags other than `allowed`, and positional arguments beyond the first `positional`.
    pub fn only_with(&self, allowed: &[&str], positional: usize) -> Result<(), Usage> {
        if let Some((f, _)) = self.flags.iter().find(|(f, _)| !allowed.contains(&f.as_str())) {
            return Err(Usage(format!("`{}` takes no --{f}", self.command)));
        }
        if self.positional.len() > positional {
            return Err(Usage(format!("unexpected argument `{}`", self.positional.get(positional).map_or("", String::as_str))));
        }
        Ok(())
    }

    pub fn flag(&self, name: &str) -> bool {
        self.flags.iter().any(|(f, _)| f == name)
    }

    pub fn value(&self, name: &str) -> Option<&str> {
        self.flags.iter().find(|(f, _)| f == name).and_then(|(_, v)| v.as_deref())
    }

    pub fn values(&self, name: &str) -> Vec<&str> {
        self.flags.iter().filter(|(f, _)| f == name).filter_map(|(_, v)| v.as_deref()).collect()
    }

    pub fn required(&self, name: &str) -> Result<&str, Usage> {
        self.value(name).ok_or_else(|| Usage(format!("--{name} is required")))
    }

    pub fn positional(&self, i: usize) -> Option<&str> {
        self.positional.get(i).map(String::as_str)
    }
}

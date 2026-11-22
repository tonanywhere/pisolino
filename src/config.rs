use crate::Result;
use std::{
    ffi::{OsStr, OsString},
    path::PathBuf,
    time::Duration,
};

const DEFAULT_TIMEOUT: Duration = Duration::from_secs(15 * 60);
const DEFAULT_SHELLSAVER: bool = true;
const DEFAULT_SCENE: &str = "aquarium";

#[derive(Clone, Debug)]
pub struct Config {
    pub agent: String,
    pub timeout: Duration,
    pub shellsaver: bool,
    pub scene: String,
    pub zsh_root: Option<PathBuf>,
    pub args: Vec<OsString>,
}

impl Config {
    pub fn parse(args: Vec<OsString>) -> Result<Self> {
        Self::parse_with(args, |name| std::env::var_os(name))
    }

    fn parse_with(args: Vec<OsString>, env: impl Fn(&str) -> Option<OsString>) -> Result<Self> {
        let mut minutes_flag = None;
        let mut shellsaver_flag = None;
        let mut scene_flag = None;
        let mut zsh_root_flag = None;
        let mut args = args.into_iter();
        while let Some(key) = args.next() {
            if key == "--" {
                return Ok(Self {
                    agent: args
                        .next()
                        .and_then(|name| name.into_string().ok())
                        .ok_or("expected -- AGENT [OPTIONS]")?,
                    timeout: resolve(minutes_flag, "PISOLINO_MINUTES", &env, timeout)?,
                    shellsaver: resolve(shellsaver_flag, "PISOLINO_SHELLSAVER", &env, |value| {
                        Ok(shellsaver(value))
                    })?,
                    scene: resolve(scene_flag, "PISOLINO_SCENE", &env, scene)?,
                    zsh_root: zsh_root_flag
                        .or_else(|| environment(&env, "PISOLINO_SHELLSAVER_ROOT"))
                        .or_else(|| environment(&env, "ZSH"))
                        .map(PathBuf::from),
                    args: args.collect(),
                });
            }
            match key.to_str() {
                Some("--minutes") => minutes_flag = Some(option_value(&mut args)?),
                Some("--shellsaver") => shellsaver_flag = Some(option_value(&mut args)?),
                Some("--scene") => scene_flag = Some(option_value(&mut args)?),
                Some("--zsh-root") => zsh_root_flag = Some(option_value(&mut args)?),
                _ => return Err(unknown(&key).into()),
            }
        }
        Err("expected -- AGENT [OPTIONS]".into())
    }
}

fn resolve<T>(
    flag: Option<OsString>,
    name: &str,
    env: &impl Fn(&str) -> Option<OsString>,
    parse: impl Fn(Option<&OsStr>) -> Result<T>,
) -> Result<T> {
    match flag {
        Some(value) => parse(Some(&value)),
        None => match environment(env, name) {
            Some(value) => parse(Some(&value)).map_err(|error| format!("{name}: {error}").into()),
            None => parse(None),
        },
    }
}

fn environment(env: &impl Fn(&str) -> Option<OsString>, name: &str) -> Option<OsString> {
    env(name).filter(|value| !value.is_empty())
}

fn timeout(minutes: Option<&OsStr>) -> Result<Duration> {
    let Some(value) = minutes else {
        return Ok(DEFAULT_TIMEOUT);
    };
    let minutes: f64 = value.to_str().ok_or("invalid minutes")?.parse()?;
    if !minutes.is_finite() || minutes < 0.0 {
        return Err("minutes must be finite and nonnegative".into());
    }
    let timeout = Duration::try_from_secs_f64(minutes * 60.0)
        .map_err(|_| "minutes exceed supported range")?;
    if std::time::Instant::now().checked_add(timeout).is_none() {
        return Err("minutes exceed the platform timer range".into());
    }
    Ok(timeout)
}

fn shellsaver(value: Option<&OsStr>) -> bool {
    match value {
        None => DEFAULT_SHELLSAVER,
        Some(value) => !matches!(value.to_str(), Some("no" | "No" | "false" | "FALSE" | "0")),
    }
}

fn scene(value: Option<&OsStr>) -> Result<String> {
    match value {
        None => Ok(DEFAULT_SCENE.into()),
        Some(value) => match value.to_str() {
            Some(scene @ ("aquarium" | "logo" | "hermit" | "party")) => Ok(scene.into()),
            _ => Err("unknown Shellsaver scene".into()),
        },
    }
}

fn option_value(args: &mut std::vec::IntoIter<OsString>) -> Result<OsString> {
    args.next().ok_or_else(|| "missing option value".into())
}

fn unknown(key: &OsString) -> String {
    let name = key.to_string_lossy();
    let kind = if name.starts_with('-') {
        "unknown option"
    } else {
        "unknown command"
    };
    format!("{kind}: {name}")
}

#[cfg(test)]
#[path = "config_tests.rs"]
mod tests;

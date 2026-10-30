use crate::Result;
use std::{ffi::OsString, path::PathBuf, time::Duration};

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
        let mut config = Self {
            agent: String::new(),
            timeout: Duration::from_secs(900),
            shellsaver: true,
            scene: "aquarium".into(),
            zsh_root: std::env::var_os("ZSH").map(PathBuf::from),
            args: Vec::new(),
        };
        let mut args = args.into_iter();
        while let Some(key) = args.next() {
            if key == "--" {
                config.agent = args
                    .next()
                    .and_then(|name| name.into_string().ok())
                    .ok_or("expected -- AGENT [OPTIONS]")?;
                config.args = args.collect();
                return Ok(config);
            }
            match key.to_str() {
                Some("--minutes") => {
                    let value = option_value(&mut args)?;
                    let minutes: f64 = value.to_str().ok_or("invalid minutes")?.parse()?;
                    if !minutes.is_finite() || minutes < 0.0 {
                        return Err("minutes must be finite and nonnegative".into());
                    }
                    config.timeout = Duration::try_from_secs_f64(minutes * 60.0)
                        .map_err(|_| "minutes exceed supported range")?;
                    if std::time::Instant::now()
                        .checked_add(config.timeout)
                        .is_none()
                    {
                        return Err("minutes exceed the platform timer range".into());
                    }
                }
                Some("--shellsaver") => {
                    let value = option_value(&mut args)?;
                    config.shellsaver =
                        !matches!(value.to_str(), Some("no" | "No" | "false" | "FALSE" | "0"))
                }
                Some("--scene") => match option_value(&mut args)?.to_str() {
                    Some(scene @ ("aquarium" | "logo" | "hermit" | "party")) => {
                        config.scene = scene.into()
                    }
                    _ => return Err("unknown Shellsaver scene".into()),
                },
                Some("--zsh-root") => config.zsh_root = Some(option_value(&mut args)?.into()),
                _ => return Err(unknown(&key).into()),
            }
        }
        Err("expected -- AGENT [OPTIONS]".into())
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

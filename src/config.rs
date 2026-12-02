use crate::{shellsaver, Result};
use std::{
    ffi::{OsStr, OsString},
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
    time::Duration,
};

const DEFAULT_TIMEOUT: Duration = Duration::from_secs(15 * 60);
const DEFAULT_SHELLSAVER: &str = "rmatrix";
const CONFIG_FILE: &str = ".config/pisolino/config.toml";

#[derive(Clone, Debug)]
pub struct Config {
    pub agent: String,
    pub timeout: Duration,
    pub shellsaver: String,
    pub pause_when_unfocused: bool,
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
        let mut zsh_root_flag = None;
        let mut args = args.into_iter();
        while let Some(key) = args.next() {
            if key == "--" {
                let agent = args
                    .next()
                    .and_then(|name| name.into_string().ok())
                    .ok_or("expected -- AGENT [OPTIONS]")?;
                let timeout = resolve(minutes_flag, "PISOLINO_MINUTES", &env, timeout)?;
                let settings = load_settings(&env)?;
                return Ok(Self {
                    agent,
                    timeout,
                    shellsaver: resolve_shellsaver_with(shellsaver_flag, &env, settings.as_ref())?,
                    pause_when_unfocused: settings
                        .as_ref()
                        .map_or(Ok(true), LoadedConfig::pause_when_unfocused)?,
                    zsh_root: zsh_root(zsh_root_flag, &env),
                    args: args.collect(),
                });
            }
            match key.to_str() {
                Some("--minutes") => minutes_flag = Some(option_value(&mut args)?),
                Some("--shellsaver") => shellsaver_flag = Some(option_value(&mut args)?),
                Some("--zsh-root") => zsh_root_flag = Some(option_value(&mut args)?),
                _ => return Err(unknown(&key).into()),
            }
        }
        Err("expected -- AGENT [OPTIONS]".into())
    }
}

pub(crate) fn resolve<T>(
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

pub(crate) fn zsh_root(
    flag: Option<OsString>,
    env: &impl Fn(&str) -> Option<OsString>,
) -> Option<PathBuf> {
    flag.or_else(|| environment(env, "PISOLINO_SHELLSAVER_ROOT"))
        .or_else(|| environment(env, "ZSH"))
        .map(PathBuf::from)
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

pub(crate) fn shellsaver(value: Option<&OsStr>) -> Result<String> {
    match value {
        None => Ok(DEFAULT_SHELLSAVER.into()),
        Some(value) => {
            let name = value.to_str().ok_or("unknown shellsaver")?;
            if shellsaver::lookup(name).is_some() {
                Ok(name.into())
            } else {
                Err("unknown shellsaver".into())
            }
        }
    }
}

pub(crate) fn resolve_shellsaver(
    flag: Option<OsString>,
    env: &impl Fn(&str) -> Option<OsString>,
) -> Result<String> {
    if flag.is_some() || environment(env, "PISOLINO_SHELLSAVER").is_some() {
        return resolve_shellsaver_with(flag, env, None);
    }
    let settings = load_settings(env)?;
    resolve_shellsaver_with(None, env, settings.as_ref())
}

fn resolve_shellsaver_with(
    flag: Option<OsString>,
    env: &impl Fn(&str) -> Option<OsString>,
    settings: Option<&LoadedConfig>,
) -> Result<String> {
    if let Some(value) = flag {
        return shellsaver(Some(&value));
    }
    if let Some(value) = environment(env, "PISOLINO_SHELLSAVER") {
        return shellsaver(Some(&value))
            .map_err(|error| format!("PISOLINO_SHELLSAVER: {error}").into());
    }
    match settings {
        Some(settings) => match settings.shellsaver()? {
            Some(name) => shellsaver(Some(OsStr::new(&name)))
                .map_err(|error| format!("{}: {error}", settings.path.display()).into()),
            None => Ok(DEFAULT_SHELLSAVER.into()),
        },
        None => Ok(DEFAULT_SHELLSAVER.into()),
    }
}

pub(crate) fn pause_when_unfocused(env: &impl Fn(&str) -> Option<OsString>) -> Result<bool> {
    load_settings(env)?
        .as_ref()
        .map_or(Ok(true), LoadedConfig::pause_when_unfocused)
}

pub(crate) fn config_path(env: &impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    environment(env, "HOME").map(|home| PathBuf::from(home).join(CONFIG_FILE))
}

struct LoadedConfig {
    path: PathBuf,
    document: toml_edit::DocumentMut,
}

impl LoadedConfig {
    fn shellsaver(&self) -> Result<Option<String>> {
        match self.document.get("shellsaver") {
            None => Ok(None),
            Some(value) => value
                .as_str()
                .map(|name| Some(name.to_owned()))
                .ok_or_else(|| format!("{}: unknown shellsaver", self.path.display()).into()),
        }
    }

    fn pause_when_unfocused(&self) -> Result<bool> {
        match self.document.get("pause_when_unfocused") {
            None => Ok(true),
            Some(value) => value.as_bool().ok_or_else(|| {
                format!(
                    "{}: pause_when_unfocused must be true or false",
                    self.path.display()
                )
                .into()
            }),
        }
    }
}

fn load_settings(env: &impl Fn(&str) -> Option<OsString>) -> Result<Option<LoadedConfig>> {
    let Some(path) = config_path(env) else {
        return Ok(None);
    };
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(format!("{}: {error}", path.display()).into()),
    };
    if text.trim().is_empty() {
        return Ok(None);
    }
    let document = text
        .parse::<toml_edit::DocumentMut>()
        .map_err(|error| format!("{}: {error}", path.display()))?;
    Ok(Some(LoadedConfig { path, document }))
}

pub(crate) fn save_shellsaver(path: &Path, name: &str) -> Result<()> {
    let mut document = match std::fs::read_to_string(path) {
        Ok(text) if !text.trim().is_empty() => text
            .parse::<toml_edit::DocumentMut>()
            .map_err(|error| format!("{}: {error}", path.display()))?,
        Ok(_) => toml_edit::DocumentMut::default(),
        Err(error) if error.kind() == ErrorKind::NotFound => toml_edit::DocumentMut::default(),
        Err(error) => return Err(format!("{}: {error}", path.display()).into()),
    };
    document["shellsaver"] = toml_edit::value(name);
    let parent = path
        .parent()
        .ok_or_else(|| format!("{}: has no parent directory", path.display()))?;
    std::fs::create_dir_all(parent).map_err(|error| format!("{}: {error}", parent.display()))?;
    let target = match std::fs::canonicalize(path) {
        Ok(target) => target,
        Err(error) if error.kind() == ErrorKind::NotFound => path.to_path_buf(),
        Err(error) => return Err(format!("{}: {error}", path.display()).into()),
    };
    let permissions = std::fs::metadata(&target)
        .ok()
        .map(|metadata| metadata.permissions());
    let target_parent = target
        .parent()
        .ok_or_else(|| format!("{}: has no parent directory", target.display()))?;
    let mut text = document.to_string();
    if !text.ends_with('\n') {
        text.push('\n');
    }
    let mut builder = tempfile::Builder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(std::fs::Permissions::from_mode(0o666));
    }
    let mut temporary = builder
        .tempfile_in(target_parent)
        .map_err(|error| format!("{}: {error}", target_parent.display()))?;
    if let Some(permissions) = permissions {
        temporary
            .as_file()
            .set_permissions(permissions)
            .map_err(|error| format!("{}: {error}", target.display()))?;
    }
    temporary
        .write_all(text.as_bytes())
        .map_err(|error| format!("{}: {error}", target.display()))?;
    temporary
        .persist(&target)
        .map_err(|error| format!("{}: {}", target.display(), error.error))?;
    Ok(())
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

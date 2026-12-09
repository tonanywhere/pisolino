use crate::Result;
use serde_json::{json, Value};
use std::{
    ffi::OsString,
    path::{Component, Path, PathBuf},
};

pub(super) struct Environment {
    opencode_config_dir: Option<PathBuf>,
    xdg_config_home: Option<PathBuf>,
    home: Option<PathBuf>,
}

impl Environment {
    pub(super) fn from_process() -> Self {
        Self::from_lookup(|name| std::env::var_os(name))
    }

    fn from_lookup(lookup: impl Fn(&str) -> Option<OsString>) -> Self {
        let value = |name: &str| {
            lookup(name)
                .filter(|value| !value.is_empty())
                .map(PathBuf::from)
        };
        Self {
            opencode_config_dir: value("OPENCODE_CONFIG_DIR"),
            xdg_config_home: value("XDG_CONFIG_HOME"),
            home: value("HOME"),
        }
    }

    fn config_directory(&self) -> Option<PathBuf> {
        if let Some(directory) = &self.opencode_config_dir {
            return Some(directory.clone());
        }
        if let Some(directory) = &self.xdg_config_home {
            return Some(directory.join("opencode"));
        }
        self.home.as_ref().map(|home| home.join(".config/opencode"))
    }
}

pub(super) fn overlay(reporter: &Path) -> Result<Value> {
    load(&Environment::from_process(), reporter)
}

fn load(environment: &Environment, reporter: &Path) -> Result<Value> {
    let directory = environment.config_directory();
    let user = directory
        .as_ref()
        .and_then(|directory| std::fs::read(directory.join("cli.json")).ok())
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok());
    build(reporter, user.as_ref(), directory.as_deref())
}

pub(super) fn build(
    reporter: &Path,
    user: Option<&Value>,
    config_directory: Option<&Path>,
) -> Result<Value> {
    let reporter = reporter
        .to_str()
        .ok_or("opencode v2 reporter path is not valid UTF-8")?;
    let mut plugins: Vec<Value> = user
        .and_then(|value| value.get("plugins"))
        .and_then(Value::as_array)
        .map(|plugins| {
            plugins
                .iter()
                .map(|entry| match config_directory {
                    Some(directory) => absolutize(entry, directory),
                    None => entry.clone(),
                })
                .collect()
        })
        .unwrap_or_default();
    plugins.push(Value::String(reporter.to_owned()));
    Ok(json!({ "plugins": plugins }))
}

fn absolutize(entry: &Value, base: &Path) -> Value {
    match entry {
        Value::String(spec) => Value::String(absolute(spec, base)),
        Value::Object(object) => {
            let mut copy = object.clone();
            if let Some(Value::String(package)) = object.get("package") {
                copy.insert("package".to_owned(), Value::String(absolute(package, base)));
            }
            Value::Object(copy)
        }
        value => value.clone(),
    }
}

fn absolute(spec: &str, base: &Path) -> String {
    if spec.starts_with('/')
        || spec.starts_with('@')
        || spec.starts_with('-')
        || is_scheme(spec)
        || !spec.contains('/')
    {
        return spec.to_owned();
    }
    let base = if base.is_absolute() {
        base.to_path_buf()
    } else {
        match std::env::current_dir() {
            Ok(directory) => directory.join(base),
            Err(_) => return spec.to_owned(),
        }
    };
    normalize(base.join(spec))
        .to_str()
        .map(str::to_owned)
        .unwrap_or_else(|| spec.to_owned())
}

fn is_scheme(spec: &str) -> bool {
    let Some((scheme, _)) = spec.split_once(':') else {
        return false;
    };
    scheme.starts_with(|character: char| character.is_ascii_alphabetic())
        && scheme.chars().all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '+' | '-' | '.')
        })
}

fn normalize(path: PathBuf) -> PathBuf {
    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                normalized.pop();
            }
            component => normalized.push(component.as_os_str()),
        }
    }
    normalized
}

#[cfg(test)]
#[path = "cli_config_tests.rs"]
mod tests;

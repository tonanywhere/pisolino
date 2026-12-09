use super::*;
use serde_json::json;
use std::{ffi::OsString, os::unix::ffi::OsStringExt, path::PathBuf};

fn reporter() -> PathBuf {
    PathBuf::from("/tmp/reporter/v2")
}

#[test]
fn overlay_without_user_config_holds_only_reporter() {
    assert_eq!(
        build(&reporter(), None, None).unwrap(),
        json!({ "plugins": ["/tmp/reporter/v2"] })
    );
}

#[test]
fn overlay_keeps_package_and_disable_entries_verbatim() {
    let plugins = json!([
        "opencode-foo",
        "@scope/pkg",
        "-opencode-bar",
        { "package": "pkg", "options": { "x": 1 } }
    ]);
    let user = json!({ "plugins": plugins });
    let overlay = build(&reporter(), Some(&user), Some(Path::new("/cfg"))).unwrap();
    let mut expected = plugins.as_array().expect("plugins").clone();
    expected.push(json!("/tmp/reporter/v2"));
    assert_eq!(overlay["plugins"], serde_json::Value::Array(expected));
}

#[test]
fn config_directory_prefers_opencode_config_dir() {
    let environment = Environment {
        opencode_config_dir: Some(PathBuf::from("/cfg")),
        xdg_config_home: Some(PathBuf::from("/xdg")),
        home: Some(PathBuf::from("/home")),
    };
    assert_eq!(environment.config_directory(), Some(PathBuf::from("/cfg")));
}

#[test]
fn config_directory_falls_back_to_xdg() {
    let environment = Environment {
        opencode_config_dir: None,
        xdg_config_home: Some(PathBuf::from("/xdg")),
        home: Some(PathBuf::from("/home")),
    };
    assert_eq!(
        environment.config_directory(),
        Some(PathBuf::from("/xdg/opencode"))
    );
}

#[test]
fn config_directory_falls_back_to_home() {
    let environment = Environment {
        opencode_config_dir: None,
        xdg_config_home: None,
        home: Some(PathBuf::from("/home")),
    };
    assert_eq!(
        environment.config_directory(),
        Some(PathBuf::from("/home/.config/opencode"))
    );
}

#[test]
fn overlay_makes_relative_paths_absolute() {
    let user = json!({
        "plugins": [
            "./plugins/a",
            "../shared/b",
            "plugins/c",
            { "package": "./plugins/d" }
        ]
    });
    let overlay = build(&reporter(), Some(&user), Some(Path::new("/cfg/opencode"))).unwrap();
    assert_eq!(
        overlay["plugins"],
        json!([
            "/cfg/opencode/plugins/a",
            "/cfg/shared/b",
            "/cfg/opencode/plugins/c",
            { "package": "/cfg/opencode/plugins/d" },
            "/tmp/reporter/v2"
        ])
    );
}

#[test]
fn overlay_keeps_absolute_and_scheme_specs() {
    let user = json!({
        "plugins": [
            "/abs/e",
            "file:///abs/f",
            "github:user/repo",
            "foo:bar/x",
            "https://host/p.tgz"
        ]
    });
    let overlay = build(&reporter(), Some(&user), Some(Path::new("/cfg/opencode"))).unwrap();
    assert_eq!(
        overlay["plugins"],
        json!([
            "/abs/e",
            "file:///abs/f",
            "github:user/repo",
            "foo:bar/x",
            "https://host/p.tgz",
            "/tmp/reporter/v2"
        ])
    );
}

#[test]
fn relative_config_directory_yields_absolute_paths() {
    let cwd = std::env::current_dir().unwrap();
    assert_eq!(
        PathBuf::from(absolute("./plugins/a", Path::new("relative"))),
        cwd.join("relative/plugins/a")
    );
    assert_eq!(
        PathBuf::from(absolute("../../x", Path::new("relative"))),
        cwd.parent().unwrap().join("x")
    );
    assert_eq!(
        PathBuf::from(absolute("../shared/b", Path::new("."))),
        cwd.parent().unwrap().join("shared/b")
    );
}

#[test]
fn non_utf8_base_keeps_relative_specs_verbatim() {
    let base = PathBuf::from(OsString::from_vec(vec![b'/', 0xff]));
    assert_eq!(absolute("./plugins/a", &base), "./plugins/a");
}

#[test]
fn overlay_ignores_non_array_plugins() {
    for plugins in [
        json!("opencode-foo"),
        json!({ "package": "pkg" }),
        json!(null),
    ] {
        let user = json!({ "plugins": plugins });
        let overlay = build(&reporter(), Some(&user), None).unwrap();
        assert_eq!(overlay, json!({ "plugins": ["/tmp/reporter/v2"] }));
    }
}

#[test]
fn overlay_has_only_plugins_key() {
    let user = json!({
        "plugins": [],
        "theme": "system",
        "tabs": { "enabled": true }
    });
    let overlay = build(&reporter(), Some(&user), None).unwrap();
    let keys: Vec<&str> = overlay
        .as_object()
        .expect("overlay is an object")
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(keys, ["plugins"]);
}

#[test]
fn environment_ignores_empty_values() {
    let environment = Environment::from_lookup(|name| match name {
        "OPENCODE_CONFIG_DIR" => Some(OsString::new()),
        "XDG_CONFIG_HOME" => Some(OsString::from("/xdg")),
        "HOME" => Some(OsString::from("/home")),
        _ => None,
    });
    assert_eq!(
        environment.config_directory(),
        Some(PathBuf::from("/xdg/opencode"))
    );
}

#[test]
fn load_resolves_relative_plugins_against_the_config_directory() {
    let directory = tempfile::tempdir().unwrap();
    std::fs::write(
        directory.path().join("cli.json"),
        json!({ "plugins": ["./plugins/a"] }).to_string(),
    )
    .unwrap();
    let environment = Environment {
        opencode_config_dir: Some(directory.path().to_path_buf()),
        xdg_config_home: None,
        home: None,
    };
    let overlay = load(&environment, &reporter()).unwrap();
    let expected = directory
        .path()
        .join("plugins/a")
        .to_str()
        .unwrap()
        .to_owned();
    assert_eq!(overlay["plugins"], json!([expected, "/tmp/reporter/v2"]));
}

#[test]
fn missing_user_cli_json_keeps_reporter_only() {
    let directory = tempfile::tempdir().unwrap();
    let environment = Environment {
        opencode_config_dir: Some(directory.path().to_path_buf()),
        xdg_config_home: None,
        home: None,
    };
    assert_eq!(
        load(&environment, &reporter()).unwrap(),
        json!({ "plugins": ["/tmp/reporter/v2"] })
    );
}

#[test]
fn invalid_user_cli_json_keeps_reporter_only() {
    let directory = tempfile::tempdir().unwrap();
    std::fs::write(directory.path().join("cli.json"), b"{not json").unwrap();
    let environment = Environment {
        opencode_config_dir: Some(directory.path().to_path_buf()),
        xdg_config_home: None,
        home: None,
    };
    assert_eq!(
        load(&environment, &reporter()).unwrap(),
        json!({ "plugins": ["/tmp/reporter/v2"] })
    );
}

#[test]
fn non_utf8_reporter_path_is_an_error() {
    let path = PathBuf::from(OsString::from_vec(vec![b'/', 0xff]));
    assert!(build(&path, None, None).is_err());
}

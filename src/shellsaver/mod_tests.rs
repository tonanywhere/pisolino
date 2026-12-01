use super::*;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::PermissionsExt;

#[test]
fn table_lists_every_builtin_once() {
    let mut names: Vec<_> = names().collect();
    names.sort_unstable();
    assert_eq!(
        names,
        ["aquarium", "cmatrix", "hermit", "logo", "party", "rmatrix", "static"]
    );
    for name in names {
        assert_eq!(lookup(name).map(Shellsaver::name), Some(name));
    }
}

#[test]
fn list_shows_every_builtin() {
    let lines = listing(&Options::default(), "static");
    assert_eq!(lines.len(), names().count());
    for name in names() {
        assert!(
            lines
                .iter()
                .any(|line| line.contains(&format!(" {name}: "))),
            "{name} missing from {lines:?}"
        );
    }
}

#[test]
fn list_marks_selected() {
    let lines = listing(&Options::default(), "cmatrix");
    let marked: Vec<_> = lines.iter().filter(|line| line.starts_with('*')).collect();
    assert_eq!(marked.len(), 1);
    assert!(marked[0].contains(" cmatrix: "));
}

#[test]
fn list_shows_reason_when_not_ready() {
    let directory = tempfile::tempdir().unwrap();
    let options = Options {
        path: Some(directory.path().as_os_str().to_owned()),
        ..Options::default()
    };
    let lines = listing(&options, "static");
    assert!(lines
        .iter()
        .any(|line| line.contains(" cmatrix: needs cmatrix on PATH")));
}

#[test]
fn static_is_ready_and_draws_itself() {
    let shellsaver = lookup("static").unwrap();
    assert!(matches!(shellsaver, Shellsaver::Static));
    assert_eq!(shellsaver.readiness(&Options::default()), Readiness::Ready);
}

#[test]
fn embedded_resolves_to_draw_only_self_exec() {
    let IdleScreen::Program {
        name,
        command,
        input,
    } = resolve("rmatrix", &Options::default()).unwrap()
    else {
        panic!("rmatrix resolved to the static idle screen");
    };
    assert_eq!(name, "rmatrix");
    assert_eq!(command.get_program(), "/proc/self/exe");
    assert_eq!(
        command.get_args().collect::<Vec<_>>(),
        ["__shellsaver", "rmatrix"]
    );
    assert_eq!(input, InputMode::DrawOnly);
}

#[test]
fn embedded_is_ready() {
    let shellsaver = lookup("rmatrix").unwrap();
    assert_eq!(shellsaver.readiness(&Options::default()), Readiness::Ready);
    assert!(listing(&Options::default(), "rmatrix")
        .iter()
        .any(|line| line.contains(" rmatrix: ready")));
}

#[test]
fn embedded_lookup_finds_only_embedded() {
    assert!(embedded(std::ffi::OsStr::new("rmatrix")).is_some());
    for name in ["cmatrix", "static", "nope", "RMAtrix"] {
        assert!(
            embedded(std::ffi::OsStr::new(name)).is_none(),
            "{name} is not embedded"
        );
    }
    let non_utf8 = std::ffi::OsStr::from_bytes(b"rmatrix\xff");
    assert!(
        embedded(non_utf8).is_none(),
        "non-UTF-8 name is not embedded"
    );
}

#[test]
fn ohmyzsh_scenes_read_own_keys() {
    for name in ["aquarium", "logo", "hermit", "party"] {
        let Shellsaver::External(external) = lookup(name).unwrap() else {
            panic!("{name} is not an external shellsaver");
        };
        assert_eq!(external.input, InputMode::OwnKeys);
    }
}

#[test]
fn ohmyzsh_scenes_are_not_ready_without_root() {
    for name in ["aquarium", "logo", "hermit", "party"] {
        let shellsaver = lookup(name).unwrap();
        assert_eq!(
            shellsaver.readiness(&Options::default()),
            Readiness::NotReady("needs an Oh My Zsh root with tools/shellsaver.zsh")
        );
    }
}

#[test]
fn ohmyzsh_scenes_are_not_ready_without_the_script() {
    let root = tempfile::tempdir().unwrap();
    let options = Options {
        zsh_root: Some(root.path().into()),
        ..Options::default()
    };
    for name in ["aquarium", "logo", "hermit", "party"] {
        let shellsaver = lookup(name).unwrap();
        assert_eq!(
            shellsaver.readiness(&options),
            Readiness::NotReady("needs tools/shellsaver.zsh in the root")
        );
    }
}

#[test]
fn ohmyzsh_command_passes_scene() {
    let root = tempfile::tempdir().unwrap();
    let tools = root.path().join("tools");
    std::fs::create_dir(&tools).unwrap();
    std::fs::write(tools.join("shellsaver.zsh"), "").unwrap();
    let options = Options {
        zsh_root: Some(root.path().into()),
        ..Options::default()
    };

    let shellsaver = lookup("logo").unwrap();
    assert_eq!(shellsaver.readiness(&options), Readiness::Ready);
    let Shellsaver::External(external) = shellsaver else {
        panic!("logo is not an external shellsaver");
    };
    let command = (external.command)(&options);
    let script = tools.join("shellsaver.zsh");
    assert_eq!(command.get_program(), "zsh");
    assert_eq!(
        command.get_args().collect::<Vec<_>>(),
        ["-f", script.to_str().unwrap(), "logo"]
    );
}

#[test]
fn static_resolves_to_static() {
    assert!(matches!(
        resolve("static", &Options::default()),
        Ok(IdleScreen::Static)
    ));
}

#[test]
fn ready_program_resolves_to_program() {
    let directory = tempfile::tempdir().unwrap();
    let program = directory.path().join("cmatrix");
    std::fs::write(&program, "").unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    let options = Options {
        path: Some(directory.path().as_os_str().to_owned()),
        ..Options::default()
    };

    let IdleScreen::Program {
        name,
        command,
        input,
    } = resolve("cmatrix", &options).unwrap()
    else {
        panic!("cmatrix resolved to the static idle screen");
    };
    assert_eq!(name, "cmatrix");
    assert_eq!(command.get_program(), "cmatrix");
    assert_eq!(input, InputMode::DrawOnly);
}

#[test]
fn not_ready_returns_reason() {
    let directory = tempfile::tempdir().unwrap();
    let options = Options {
        path: Some(directory.path().as_os_str().to_owned()),
        ..Options::default()
    };

    match resolve("cmatrix", &options) {
        Err(ResolveError::NotReady(reason)) => assert_eq!(reason, "needs cmatrix on PATH"),
        Ok(_) => panic!("cmatrix resolved without its program on PATH"),
        Err(other) => panic!("unexpected resolver error: {other:?}"),
    }
}

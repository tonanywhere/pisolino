use super::*;

#[test]
fn table_lists_every_builtin_once() {
    let mut names: Vec<_> = names().collect();
    names.sort_unstable();
    assert_eq!(
        names,
        ["aquarium", "cmatrix", "hermit", "logo", "party", "static"]
    );
    for name in names {
        assert_eq!(lookup(name).map(|spec| spec.name), Some(name));
    }
}

#[test]
fn static_is_ready_and_draws_itself() {
    let spec = lookup("static").unwrap();
    assert_eq!((spec.readiness)(&Options::default()), Readiness::Ready);
    assert_eq!(spec.input, InputMode::OwnKeys);
    assert!(spec.command.is_none());
}

#[test]
fn ohmyzsh_scenes_read_own_keys() {
    for name in ["aquarium", "logo", "hermit", "party"] {
        assert_eq!(lookup(name).unwrap().input, InputMode::OwnKeys);
    }
}

#[test]
fn ohmyzsh_scenes_are_not_ready_without_root() {
    for name in ["aquarium", "logo", "hermit", "party"] {
        let spec = lookup(name).unwrap();
        assert_eq!(
            (spec.readiness)(&Options::default()),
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
        let spec = lookup(name).unwrap();
        assert_eq!(
            (spec.readiness)(&options),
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

    let spec = lookup("logo").unwrap();
    assert_eq!((spec.readiness)(&options), Readiness::Ready);
    let command = (spec.command.unwrap())(&options);
    let script = tools.join("shellsaver.zsh");
    assert_eq!(command.get_program(), "zsh");
    assert_eq!(
        command.get_args().collect::<Vec<_>>(),
        ["-f", script.to_str().unwrap(), "logo"]
    );
}
